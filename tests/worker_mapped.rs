//! Native evidence through the named worker and shared report path.
#![cfg(unix)]
#![allow(clippy::unwrap_used, reason = "test fixtures")]
mod common;
use omnicaliber_core::execution::run_results::OutcomeStatus;
use omnicaliber_core::{
    artifacts::evidence::{Location, Snapshot},
    execution::run_results::{Gate, RunReport},
    plugins::Cancellation,
};
use serde_json::{Value, json};
use std::{fs, path::Path};

struct Fixture(tempfile::TempDir);
impl Fixture {
    fn new(format: &str, reference: &str) -> Self {
        let fixture = Self(tempfile::tempdir().unwrap());
        let (derivation, backend) = match format {
            "docx" => ("docx-text", "xberg"),
            "audio" => ("audio-transcript", "command"),
            _ => ("pdf-text", "poppler"),
        };
        fixture.write("manifest.json", &json!({"protocol":2,"id":"compare","version":"1.0.0","command":["python3","./worker.py"],"rules":{"compare":{"requires":["omnicaliber/fact-inputs@1"],"inputs":{"left":{"capability":"omnicaliber/mapped-prose@1"},"right":{"capability":"omnicaliber/mapped-prose@1","source":"reference"}},"options_schema":{"type":"object"}}}}));
        fixture.write("policy.json", &json!({"plugins":[{"manifest":"manifest.json","version":"1.0.0"}],"rules":{"compare/compare":{}},"sources":{"reference":reference},"extractors":{derivation:{"backend":backend,"command":"./extractor"},"pdf-text":{"backend":"poppler","command":"./pdf-extractor"}},"source_memory_mib":8}));
        fs::write(fixture.path("worker.py"), r"import json,sys
r=json.loads(sys.stdin.readline())
inputs=r['inputs']
facts=[{'input':name,'identity':v['identity'],'fact':v['segments'][0]['id']} for name,v in inputs.items() if v['segments']]
result={'inputs':{name:{k:v[k] for k in ('identity','capability','snapshot')} for name,v in inputs.items()},'findings':[{'message':'observed difference','facts':facts}] if facts else []}
print(json.dumps({'protocol':2,'request':r['request'],'export':r['export'],'id':'compare','version':'1.0.0','result':result}))
").unwrap();
        fixture
    }
    fn path(&self, name: &str) -> std::path::PathBuf {
        self.0.path().join(name)
    }
    fn write(&self, name: &str, value: &Value) {
        fs::write(self.path(name), value.to_string()).unwrap();
    }
    fn executable(&self, name: &str, body: &str) {
        let path = self.path(name);
        common::write_executable(&path, &format!("#!/usr/bin/env python3\n{body}"));
    }
    async fn run(&self, name: &str) -> RunReport {
        common::Checker::load(common::registry(), &self.path("policy.json"))
            .unwrap()
            .run(&[self.path(name)], &[], false, &Cancellation::default())
            .await
            .unwrap()
    }
}

#[tokio::test]
async fn docx_pdf_use_captured_originals_after_deletion_and_report_native_locations() {
    let fixture = Fixture::new("docx", "reference.pdf");
    let original = b"PK\x00\xffcaptured docx";
    fs::write(fixture.path("input.docx"), original).unwrap();
    let pdf = include_bytes!("../examples/extraction-revisions/before.pdf");
    fs::write(fixture.path("reference.pdf"), pdf).unwrap();
    let output = json!({"result":{"content":"Statement","mime_type":"application/vnd.openxmlformats-officedocument.wordprocessingml.document","document":{"nodes":[{"id":"n1","content_layer":"body","content":{"node_type":"paragraph","text":"Statement"}},{"id":"unsupported","content_layer":"body","content":{"node_type":"drawing"}}]}}});
    fixture.executable(
        "extractor",
        &format!(
            r"import json,sys,pathlib
if '--version' in sys.argv:
    pathlib.Path({docx:?}).unlink()
    pathlib.Path({pdf:?}).unlink()
    print('xberg 1.5.5')
else:
    assert sys.stdin.buffer.read() == b'PK\x00\xffcaptured docx'
    print({output:?})
",
            docx = fixture.path("input.docx").display().to_string(),
            pdf = fixture.path("reference.pdf").display().to_string(),
            output = output.to_string()
        ),
    );
    fixture.executable("pdf-extractor", r#"import sys
assert sys.stdin.buffer.read().startswith(b'%PDF')
print('<html><body><doc><page width="612" height="792"><flow><block><line><word xMin="10" yMin="10" xMax="40" yMax="20">Reference</word></line></block></flow></page></doc></body></html>')
"#);
    let report = fixture.run("input.docx").await;
    let artifact = &report.artifacts()[0];
    assert_eq!(artifact.findings().len(), 1, "{:?}", artifact.failures());
    assert_eq!(report.gate(), Gate::Error);
    assert_eq!(
        artifact.snapshot().as_ref().unwrap(),
        &Snapshot::new(original)
    );
    let fragments = artifact.findings()[0].fragments();
    assert!(matches!(
        fragments[0].evidence.locations()[0],
        Location::DerivedNode { .. }
    ));
    assert_eq!(
        fragments[0].evidence.representation().original(),
        &Snapshot::new(original)
    );
    assert!(matches!(
        fragments[1].evidence.locations()[0],
        Location::PdfText { .. }
    ));
    assert_eq!(
        fragments[1].evidence.representation().original(),
        &Snapshot::new(pdf)
    );
    assert!(
        artifact
            .outcomes()
            .iter()
            .any(|o| o.status == OutcomeStatus::Failed)
    );
    assert!(
        artifact
            .outcomes()
            .iter()
            .any(|o| o.status == OutcomeStatus::Inconclusive)
    );
    assert!(!fixture.path("input.docx").exists());
    assert!(!fixture.path("reference.pdf").exists());
}

#[tokio::test]
async fn audio_keeps_cues_unknown_confidence_omissions_and_temporary_input_lifetime() {
    let fixture = Fixture::new("audio", "terms.txt");
    fs::write(fixture.path("terms.txt"), "Written terms").unwrap();
    fs::write(fixture.path("input.wav"), b"RIFF\xffcaptured").unwrap();
    let log = fixture.path("temporary-path");
    fixture.executable("extractor", &format!(r"import json,sys,pathlib
p=pathlib.Path(sys.argv[sys.argv.index('--input')+1])
assert p.read_bytes() == b'RIFF\xffcaptured'
pathlib.Path({original:?}).write_bytes(b'changed')
pathlib.Path({log:?}).write_text(str(p))
print(json.dumps({{'duration':3,'provider':'fixture','language':'en','complete':False,'omissions':[{{'start':2,'end':3,'reason':'unintelligible'}}],'cues':[{{'text':'Spoken promise','start':0,'end':1,'speaker':'speaker'}}]}}))
",original=fixture.path("input.wav").display().to_string(),log=log.display().to_string()));
    let report = fixture.run("input.wav").await;
    let artifact = &report.artifacts()[0];
    assert_eq!(artifact.findings().len(), 1, "{:?}", artifact.failures());
    assert_eq!(report.gate(), Gate::Error);
    assert!(matches!(
        artifact.findings()[0].primary().evidence.locations()[0],
        Location::Audio { .. }
    ));
    assert!(
        artifact
            .outcomes()
            .iter()
            .any(|o| o.reason.contains("unintelligible"))
    );
    assert!(!Path::new(&fs::read_to_string(log).unwrap()).exists());
}

#[tokio::test]
async fn original_and_derived_buffers_share_admission_budget() {
    let fixture = Fixture::new("audio", "terms.txt");
    fs::write(fixture.path("terms.txt"), "terms").unwrap();
    fs::write(fixture.path("input.wav"), b"RIFF\xff").unwrap();
    let mut policy: Value =
        serde_json::from_str(&fs::read_to_string(fixture.path("policy.json")).unwrap()).unwrap();
    policy["source_memory_mib"] = json!(2);
    fixture.write("policy.json", &policy);
    fixture.executable(
        "extractor",
        "raise AssertionError('must fail admission before spawning')\n",
    );
    let report = fixture.run("input.wav").await;
    assert_eq!(report.gate(), Gate::Error);
    assert!(
        report.artifacts()[0]
            .failures()
            .iter()
            .any(|e| e.message.contains("allowance"))
    );
}

#[tokio::test]
async fn invalid_ranges_preserve_independent_native_findings() {
    let fixture = Fixture::new("audio", "terms.txt");
    fs::write(fixture.path("input.txt"), "café text").unwrap();
    fs::write(fixture.path("terms.txt"), "terms").unwrap();
    fs::write(fixture.path("worker.py"), r"import json,sys
r=json.loads(sys.stdin.readline())
f=r['inputs']['left']
ref={'input':'left','identity':f['identity'],'fact':f['segments'][0]['id']}
good={'message':'valid','facts':[dict(ref,span={'start':0,'end':5})]}
bad={'message':'invalid UTF-8 boundary','facts':[dict(ref,span={'start':3,'end':4})]}
forged={'message':'forged','facts':[dict(ref,identity='incorrect')]}
print(json.dumps({'protocol':2,'request':r['request'],'export':r['export'],'id':'compare','version':'1.0.0','result':{'inputs':{n:{k:v[k] for k in ('identity','snapshot','capability')} for n,v in r['inputs'].items()},'findings':[good,bad,forged]}}))
").unwrap();
    let report = fixture.run("input.txt").await;
    assert_eq!(report.gate(), Gate::Error);
    assert_eq!(report.artifacts()[0].findings().len(), 1);
    assert_eq!(
        report.artifacts()[0].findings()[0].primary().excerpt,
        "café"
    );
    assert_eq!(report.artifacts()[0].failures().len(), 2);
}

#[tokio::test]
async fn oversized_provider_output_is_stopped_during_collection() {
    let fixture = Fixture::new("audio", "terms.txt");
    fs::write(fixture.path("input.wav"), b"RIFF\xff").unwrap();
    fs::write(fixture.path("terms.txt"), "terms").unwrap();
    fixture.executable("extractor", "import sys\nsys.stdout.write('x' * 3000000)\n");
    let report = fixture.run("input.wav").await;
    assert_eq!(report.gate(), Gate::Error);
    assert!(
        report.artifacts()[0]
            .failures()
            .iter()
            .any(|f| f.message.contains("byte limit"))
    );
}

#[tokio::test]
async fn missing_pdf_text_keeps_failed_page_and_independent_evidence() {
    let fixture = Fixture::new("pdf", "terms.txt");
    fs::write(
        fixture.path("input.pdf"),
        include_bytes!("../examples/extraction-revisions/before.pdf"),
    )
    .unwrap();
    fs::write(fixture.path("terms.txt"), "terms").unwrap();
    fixture.executable(
        "pdf-extractor",
        r#"import sys
sys.stdin.buffer.read()
print('<html><body><doc><page width="612" height="792"></page></doc></body></html>')
"#,
    );
    let report = fixture.run("input.pdf").await;
    assert_eq!(report.gate(), Gate::Error);
    assert_eq!(report.artifacts()[0].findings().len(), 1);
    assert!(
        report.artifacts()[0]
            .outcomes()
            .iter()
            .any(|o| o.target == "page-error-0")
    );
}

#[tokio::test]
async fn equal_text_with_changed_settings_or_executable_has_a_new_identity() {
    let fixture = Fixture::new("audio", "terms.txt");
    fs::write(fixture.path("input.wav"), b"RIFF\xff").unwrap();
    fs::write(fixture.path("terms.txt"), "terms").unwrap();
    let command = "import json\nprint(json.dumps({'duration':1,'provider':'fixture','complete':True,'cues':[{'text':'same','start':0,'end':1,'confidence':1}]}))\n";
    fixture.executable("extractor", command);
    let worker = fs::read_to_string(fixture.path("worker.py"))
        .unwrap()
        .replace(
            "'message':'observed difference'",
            "'message':inputs['left']['identity']",
        );
    fs::write(fixture.path("worker.py"), worker).unwrap();
    let first = fixture.run("input.wav").await;
    let mut policy: Value =
        serde_json::from_str(&fs::read_to_string(fixture.path("policy.json")).unwrap()).unwrap();
    policy["extractors"]["audio-transcript"]["language"] = json!("fr");
    fixture.write("policy.json", &policy);
    let second = fixture.run("input.wav").await;
    fixture.executable(
        "extractor",
        &format!("{command}# changed producer revision\n"),
    );
    let third = fixture.run("input.wav").await;
    for report in [&first, &second, &third] {
        assert_eq!(
            report.gate(),
            Gate::Findings,
            "{:?}",
            report.artifacts()[0].failures()
        );
    }
    assert_ne!(
        first.artifacts()[0].findings()[0].message,
        second.artifacts()[0].findings()[0].message
    );
    assert_ne!(
        second.artifacts()[0].findings()[0].message,
        third.artifacts()[0].findings()[0].message
    );
    assert_eq!(
        first.artifacts()[0].snapshot(),
        third.artifacts()[0].snapshot()
    );
}

#[tokio::test]
async fn cancellation_terminates_extraction_and_removes_temporary_audio() {
    let fixture = Fixture::new("audio", "terms.txt");
    fs::write(fixture.path("input.wav"), b"RIFF\xff").unwrap();
    fs::write(fixture.path("terms.txt"), "terms").unwrap();
    let ready = fixture.path("ready");
    fixture.executable("extractor", &format!("import pathlib,sys,signal\npathlib.Path({:?}).write_text(sys.argv[2])\nsignal.pause()\n", ready.display().to_string()));
    let host = common::Checker::load(common::registry(), &fixture.path("policy.json")).unwrap();
    let cancellation = Cancellation::default();
    let paths = [fixture.path("input.wav")];
    let run = host.run(&paths, &[], false, &cancellation);
    let cancel = async {
        while !ready.exists() {
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        cancellation.cancel();
    };
    let (report, ()) = tokio::time::timeout(std::time::Duration::from_secs(5), async {
        tokio::join!(run, cancel)
    })
    .await
    .unwrap();
    let report = report.unwrap();
    assert_eq!(report.gate(), Gate::Error);
    assert!(
        report.artifacts()[0]
            .failures()
            .iter()
            .any(|f| f.message.contains("cancelled"))
    );
    assert!(!Path::new(&fs::read_to_string(ready).unwrap()).exists());
}

#[tokio::test]
async fn concurrent_selection_does_not_fail_tiny_mapped_inputs_on_admission() {
    let fixture = Fixture::new("audio", "reference.txt");
    fs::write(fixture.path("one.wav"), "one").unwrap();
    fs::write(fixture.path("two.wav"), "two").unwrap();
    fs::write(fixture.path("reference.txt"), "reference").unwrap();
    let mut policy: Value =
        serde_json::from_slice(&fs::read(fixture.path("policy.json")).unwrap()).unwrap();
    policy["sources"]["first"] = json!("one.wav");
    policy["sources"]["second"] = json!("two.wav");
    fixture.write("policy.json", &policy);
    fixture.executable("extractor", r"import json
print(json.dumps({'duration':1,'provider':'fixture','complete':True,'cues':[{'text':'Spoken','start':0,'end':1,'confidence':1}]}))
");
    let report = common::Checker::load(common::registry(), &fixture.path("policy.json"))
        .unwrap()
        .with_jobs(2)
        .run(
            &[fixture.path("one.wav"), fixture.path("two.wav")],
            &[],
            false,
            &Cancellation::default(),
        )
        .await
        .unwrap();
    assert_eq!(report.artifacts().len(), 2);
    for artifact in report.artifacts() {
        assert!(artifact.failures().is_empty(), "{:?}", artifact.failures());
        assert_eq!(artifact.findings().len(), 1);
    }
}
