//! Capture and failure contracts for code-analysis adapters; engine tests live with the adapters.
#![allow(clippy::unwrap_used, reason = "test fixtures")]
mod common;
use omnicaliber_core::{execution::run_results::Gate, plugins::Cancellation};
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
};

struct Fixture {
    root: tempfile::TempDir,
}
impl Fixture {
    fn new(mode: &str) -> Self {
        let fixture = Self {
            root: tempfile::tempdir().unwrap(),
        };
        let repo = Path::new(env!("CARGO_MANIFEST_DIR"));
        let boundary = repo.join("plugins/dependencies/boundary.json");
        let mut manifest: Value =
            serde_json::from_str(&fs::read_to_string(boundary).unwrap()).unwrap();
        manifest["command"] = json!(["python3", repo.join("plugins/dependencies/boundary.py")]);
        fixture.json("boundary.json", &manifest);
        fixture.json("extractor.json", &json!({"protocol":2,"id":"fixture","version":"1.0.0","command":["python3","./extract.py"],"adapters":{"imports":{"provides":["omnicaliber/code-dependencies@1"],"options_schema":{"type":"object"}}}}));
        fixture.json("policy.json", &json!({"plugins":[{"manifest":"boundary.json","version":"1.0.0"},{"manifest":"extractor.json","version":"1.0.0"}],"adapters":{"omnicaliber/code-dependencies@1":{"id":"fixture/imports","options":{"mode":mode}}},"sources":{"code":"source.py","other":"other.py"},"rules":{"dependency-boundary/standalone":{"options":{"roots":["pkg"],"forbidden":["native"]}}}}));
        fixture.json("inventory.json", &json!({"files":{"pkg/__init__.py":"code","pkg/other.py":"other"},"terminals":["native"]}));
        fixture.write("source.py", "# café\nimport native\n");
        fixture.write("other.py", "# independent\n");
        fixture.write("extract.py", r"import json,sys
r=json.loads(sys.stdin.readline()); mode=r['options']['mode']; files=r['files']; source=files['pkg/__init__.py']['source'].encode()
nodes=[{'id':'pkg','file':'pkg/__init__.py','kind':'module'},{'id':'native','kind':'terminal'}]
edges=[]
if b'import native' in source:
    start=source.index(b'import native')
    edges=[{'source':'pkg','target':'native','file':'pkg/__init__.py','span':{'start':start,'end':start+13},'kind':'runtime'}]
outcomes=[]
if mode=='partial': outcomes=[{'target':'pkg','status':'inconclusive','reason':'unresolved sibling import'}]
if mode=='invalid': edges[0]['span']['start']=6
if mode=='unknown': edges[0]['target']='not-a-node'
scanned=list(files) if mode!='omitted' else []
result={'request_identity':r['request_identity'],'producer':'fixture/1','scanned':scanned,'nodes':nodes,'imports':edges,'outcomes':outcomes}
print(json.dumps({'protocol':2,'request':r['request'],'export':r['export'],'id':'fixture','version':'1.0.0','result':result}))
");
        fixture
    }
    fn path(&self, name: &str) -> PathBuf {
        self.root.path().join(name)
    }
    fn write(&self, name: &str, text: &str) {
        fs::write(self.path(name), text).unwrap();
    }
    fn json(&self, name: &str, value: &Value) {
        self.write(name, &value.to_string());
    }
    fn host(&self) -> common::Checker {
        common::Checker::load(common::registry(), &self.path("policy.json")).unwrap()
    }
    async fn run(&self) -> omnicaliber_core::execution::run_results::RunReport {
        self.host()
            .run(
                &[self.path("inventory.json")],
                &[],
                false,
                &Cancellation::default(),
            )
            .await
            .unwrap()
    }
}

#[tokio::test]
async fn dependency_evidence_uses_original_files_and_preserves_partial_findings() {
    let fixture = Fixture::new("partial");
    let report = fixture.run().await;
    assert_eq!(report.gate(), Gate::Error);
    let artifact = &report.artifacts()[0];
    assert_eq!(artifact.findings().len(), 1);
    assert!(!artifact.failures().is_empty());
    let fragment = &artifact.findings()[0].primary();
    assert_eq!(fragment.excerpt, "import native");
    assert_eq!(fragment.span, 8..21);
    assert_eq!(
        fragment.path.as_deref(),
        fs::canonicalize(fixture.path("source.py"))
            .unwrap()
            .to_str()
    );
    assert!(
        artifact
            .outcomes()
            .iter()
            .any(|outcome| outcome.reason == "unresolved sibling import")
    );
}

#[tokio::test]
async fn missing_capture_keeps_a_known_dependency_reportable() {
    let fixture = Fixture::new("normal");
    fs::remove_file(fixture.path("other.py")).unwrap();
    let report = fixture.run().await;
    assert_eq!(report.gate(), Gate::Error);
    assert_eq!(report.artifacts()[0].findings().len(), 1);
    assert!(
        report.artifacts()[0]
            .outcomes()
            .iter()
            .any(|outcome| outcome.target == "pkg/other.py")
    );
}

#[tokio::test]
async fn invalid_ranges_endpoints_and_omitted_files_cannot_be_clean() {
    for mode in ["invalid", "unknown", "omitted"] {
        let fixture = Fixture::new(mode);
        let report = fixture.run().await;
        assert_eq!(report.gate(), Gate::Error, "{mode}");
        assert!(report.artifacts()[0].findings().is_empty(), "{mode}");
    }
}

#[tokio::test]
async fn new_runs_recapture_sources_and_inventory_membership() {
    let fixture = Fixture::new("normal");
    let host = fixture.host();
    let first = fixture.run().await;
    assert_eq!(first.gate(), Gate::Findings);
    fixture.write("source.py", "# no dependency\n");
    let second = host
        .run(
            &[fixture.path("inventory.json")],
            &[],
            false,
            &Cancellation::default(),
        )
        .await
        .unwrap();
    assert_eq!(second.gate(), Gate::Clean);
    let metadata = |report: &omnicaliber_core::execution::run_results::RunReport| {
        report.artifacts()[0].inputs()["dependency-boundary/standalone"]["dependencies"]
            .evaluation
            .clone()
    };
    assert_ne!(metadata(&first), metadata(&second));
    fixture.json(
        "inventory.json",
        &json!({"files":{"pkg/__init__.py":"code"}}),
    );
    let third = fixture.run().await;
    assert_eq!(third.gate(), Gate::Clean);
    assert_ne!(metadata(&second), metadata(&third));
}

#[tokio::test]
async fn scanner_diagnostics_preserve_evidence_and_failures() {
    let fixture = Fixture::new("normal");
    let repo = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut manifest: Value = serde_json::from_str(
        &fs::read_to_string(repo.join("plugins/dependencies/diagnostics.json")).unwrap(),
    )
    .unwrap();
    manifest["command"] = json!(["python3", repo.join("plugins/dependencies/diagnostics.py")]);
    fixture.json("boundary.json", &manifest);
    let mut adapter: Value =
        serde_json::from_str(&fs::read_to_string(fixture.path("extractor.json")).unwrap()).unwrap();
    adapter["adapters"]["imports"]["provides"] = json!(["omnicaliber/code-diagnostics@1"]);
    fixture.json("extractor.json", &adapter);
    let mut policy: Value =
        serde_json::from_str(&fs::read_to_string(fixture.path("policy.json")).unwrap()).unwrap();
    policy["rules"] = json!({"code-diagnostics/ownership":{}});
    policy["adapters"] =
        json!({"omnicaliber/code-diagnostics@1":{"id":"fixture/imports","options":{}}});
    fixture.json("policy.json", &policy);
    fixture.write("extract.py", r"import json,sys
r=json.loads(sys.stdin.readline())
result={'request_identity':r['request_identity'],'producer':'fixture/1','coverage':'named library checks','scanned':list(r['files']),'diagnostics':[{'file':'pkg/__init__.py','span':{'start':8,'end':21},'message':'ownership violation'}],'outcomes':[{'target':'pkg/__init__.py','status':'failed','reason':'compiler failed'}]}
print(json.dumps({'protocol':2,'request':r['request'],'export':r['export'],'id':'fixture','version':'1.0.0','result':result}))
");
    let report = fixture.run().await;
    assert_eq!(report.gate(), Gate::Error);
    assert_eq!(report.artifacts()[0].findings().len(), 1);
    assert_eq!(
        report.artifacts()[0].findings()[0].primary().excerpt,
        "import native"
    );
    assert!(
        report.artifacts()[0]
            .outcomes()
            .iter()
            .any(|outcome| outcome.reason == "compiler failed")
    );
}

#[tokio::test]
async fn rules_share_one_extraction_for_the_same_inventory() {
    let fixture = Fixture::new("normal");
    let mut manifest: Value =
        serde_json::from_str(&fs::read_to_string(fixture.path("boundary.json")).unwrap()).unwrap();
    manifest["rules"]["other"] = manifest["rules"]["standalone"].clone();
    manifest["command"] = json!(["python3", "./rules.py"]);
    fixture.json("boundary.json", &manifest);
    let directory = Path::new(env!("CARGO_MANIFEST_DIR")).join("plugins/dependencies");
    fixture.write("rules.py", &format!(
        "import sys\nsys.path.insert(0,{})\nfrom boundary import Worker,InputRule,check\nWorker('dependency-boundary','1.0.0',{{'standalone':InputRule(check),'other':InputRule(check)}}).serve()\n",
        serde_json::to_string(&directory).unwrap(),
    ));
    let mut policy: Value =
        serde_json::from_str(&fs::read_to_string(fixture.path("policy.json")).unwrap()).unwrap();
    policy["rules"]["dependency-boundary/other"] =
        policy["rules"]["dependency-boundary/standalone"].clone();
    fixture.json("policy.json", &policy);
    let extractor = fs::read_to_string(fixture.path("extract.py")).unwrap();
    fixture.write(
        "extract.py",
        &format!("from pathlib import Path\nwith Path(__file__).with_name('calls').open('a') as count: count.write('called\\n')\n{extractor}"),
    );
    let report = fixture.run().await;
    assert_eq!(report.gate(), Gate::Findings);
    assert_eq!(report.artifacts()[0].findings().len(), 2);
    assert_eq!(
        fs::read_to_string(fixture.path("calls")).unwrap(),
        "called\n"
    );
}
