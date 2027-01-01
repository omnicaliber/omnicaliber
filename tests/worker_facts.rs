//! Native/worker equivalence and capability failures using real Python workers.
#![allow(clippy::unwrap_used, clippy::expect_used, reason = "test fixtures")]
mod common;
use omnicaliber_core::execution::run_results::OutcomeStatus;
use omnicaliber_core::{
    artifacts::{
        headings::{HeadingArtifact, HeadingLocation},
        structured::{Document, Input, Selection},
    },
    config::Config,
    execution::{
        self,
        run_results::{Completion, Gate},
    },
    plugins::Cancellation,
};
use rules_standard::evaluation::headings;
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicUsize, Ordering},
};

struct Fixture(PathBuf);
impl Fixture {
    fn new(rule: &str) -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let root = std::env::temp_dir().join(format!(
            "worker-facts-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&root).unwrap();
        let fixture = Self(root);
        let examples = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/plugins");
        for file in ["facts.json", "facts.py"] {
            fs::copy(examples.join(file), fixture.0.join(file)).unwrap();
        }
        let package = fixture.0.join("omnicaliber_worker");
        fs::create_dir(&package).unwrap();
        for file in [
            "__init__.py",
            "_channel.py",
            "_limits.py",
            "document.py",
            "file_sets.py",
            "prose.py",
        ] {
            fs::copy(
                Path::new(env!("CARGO_MANIFEST_DIR"))
                    .join("python/omnicaliber_worker")
                    .join(file),
                package.join(file),
            )
            .unwrap();
        }
        fixture.write("policy.json", &json!({"plugins": [{"manifest":"facts.json","version":"1.0.0"}], "rules": {format!("facts/{rule}"): {}}}));
        fixture
    }
    fn write(&self, file: &str, value: &Value) {
        fs::write(self.0.join(file), serde_json::to_string(value).unwrap()).unwrap();
    }
    fn edit(&self, file: &str, edit: impl FnOnce(&mut Value)) {
        let mut value =
            serde_json::from_str(&fs::read_to_string(self.0.join(file)).unwrap()).unwrap();
        edit(&mut value);
        self.write(file, &value);
    }
    fn host(&self) -> common::Checker {
        common::Checker::load(common::opt_in_registry(), &self.0.join("policy.json")).unwrap()
    }
    async fn run(&self, name: &str, source: &str) -> execution::run_results::RunReport {
        let path = self.0.join(name);
        fs::write(&path, source).unwrap();
        self.host()
            .run(&[path], &[], false, &Cancellation::default())
            .await
            .unwrap()
    }
    fn response(&self, edit: &str) {
        fs::write(self.0.join("facts.py"), format!(r"import json, sys
r=json.loads(sys.stdin.readline())
f=r['inputs']['document']
def ref(fact):
    return {{'input':'document','identity':f['identity'],'fact':fact}}
result={{'inputs':{{'document':{{k:f[k] for k in ('identity','capability','snapshot')}}}},'findings':[]}}
{edit}
print(json.dumps({{'protocol':2,'request':r['request'],'export':r['export'],'id':'facts','version':'1.0.0','result':result}}))
")).unwrap();
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[tokio::test]
async fn source_text_retains_original_bytes_across_formats() {
    let fixture = Fixture::new("heading-increment");
    fixture.edit("facts.json", |manifest| {
        manifest["rules"]["heading-increment"]["inputs"]["document"]["capability"] =
            json!("omnicaliber/source-text@1");
    });
    fixture.response("result['findings'] = [{'message':f['text'], 'facts':[ref('document')]}]");
    for (name, source) in [
        (
            "example.md",
            "---\r\ntitle: Café\r\n---\r\n```\r\nok\r\n```",
        ),
        ("example.csv", "name,value\nCafé,1"),
        ("example.rs", "fn main() { /* Café */ }"),
        ("example.py.lock", "name = 'Café'"),
        ("example.json", r#"{"name": "Café"}"#),
        ("example.svg", "<svg><text>Café</text></svg>"),
    ] {
        let report = fixture.run(name, source).await;
        let artifact = &report.artifacts()[0];
        assert_eq!(
            artifact.findings().len(),
            1,
            "{name}: {:?}",
            artifact.failures()
        );
        let finding = &artifact.findings()[0];
        assert_eq!(finding.message, source);
        assert_eq!(finding.primary().span, 0..source.len());
        assert_eq!(finding.primary().excerpt, source);
    }
}

#[tokio::test]
async fn heading_worker_matches_native_order_and_original_witnesses() {
    let fixture = Fixture::new("heading-increment");
    for (extension, source) in [
        (
            "md",
            "# Café & tea\n\n### *Skipped*\n\n## Back\n\n##### Jump\n",
        ),
        (
            "html",
            "<h1>Café &amp; tea</h1><h3><em>Skipped</em></h3><h2>Back</h2><h5>Jump</h5>",
        ),
        ("MARKDOWN", "# Heading\n\n### Skipped\n"),
        ("HTM", "<h1>Heading</h1><h3>Skipped</h3>"),
        ("md", "No headings\n"),
        ("md", "#### First\n### Down\n### Same\n#### Up one\n"),
    ] {
        let facts = if extension == "md" || extension == "MARKDOWN" {
            omnicaliber_core::artifacts::markdown::Document::parse(source).heading_facts()
        } else {
            omnicaliber_core::artifacts::html::Document::parse(source)
                .unwrap()
                .heading_facts()
        }
        .unwrap();
        let native = headings::evaluate(&facts);
        let report = fixture.run(&format!("input.{extension}"), source).await;
        let artifact = &report.artifacts()[0];
        assert!(artifact.failures().is_empty(), "{:?}", artifact.failures());
        assert_eq!(artifact.findings().len(), native.len());
        for (actual, expected) in artifact.findings().iter().zip(native) {
            for (fragment, heading) in actual
                .fragments()
                .iter()
                .zip([expected.current, expected.previous])
            {
                let HeadingLocation::Text(span) = &heading.location else {
                    panic!("expected text")
                };
                assert_eq!(&fragment.span, span);
                assert_eq!(fragment.excerpt, source[span.clone()]);
            }
            assert_eq!(actual.fragments().len(), 2);
            assert_eq!(
                actual.message,
                format!(
                    "Heading level increases from {} to {}; increase by at most one.",
                    expected.previous.level, expected.current.level
                )
            );
        }
    }
}

#[tokio::test]
async fn date_worker_matches_native_findings_and_errors() {
    let fixture = Fixture::new("date-interval");
    for allow_equal in [true, false] {
        fixture.edit("policy.json", |v| {
            v["rules"]["facts/date-interval"] = json!({"options":{"allow_equal":allow_equal}});
        });
        let config: Config = serde_json::from_value(json!({"rules":{"omnicaliber/date-interval":{ "options": { "bounds":{"lower":"$.lower","upper":"$.upper","allow_equal":allow_equal} } }}})).unwrap();
        for (extension, source) in [
            ("json", r#"{"lower":"2026-12-04","upper":"2026-01-01"}"#),
            ("yaml", "lower: '2026-12-04'\nupper: '2026-01-01'\n"),
            ("json", r#"{"lower":"2024-02-29","upper":"2024-02-29"}"#),
            ("json", r#"{"lower":"0001-01-01","upper":"9999-12-31"}"#),
            ("json", r#"{"lower":"2026-02-29","upper":"2026-12-04"}"#),
            ("json", r#"{"lower":null,"upper":"2026-12-04"}"#),
            ("json", r#"{"upper":"2026-12-04"}"#),
            ("json", r#"{"lower":2,"upper":"2026-12-04"}"#),
        ] {
            let document = if extension == "json" {
                Document::parse_json(source)
            } else {
                Document::parse_yaml(source)
            }
            .unwrap();
            let native = execution::lint_structured(
                &Input::from_document(document),
                &Selection::default().compile().unwrap(),
                &config.select(common::registry(), &[]).unwrap(),
                None,
            )
            .await;
            assert!(!native.planned());
            let native = native.into_artifacts().remove(0);
            let worker = fixture.run(&format!("input.{extension}"), source).await;
            let artifact = &worker.artifacts()[0];
            assert_eq!(
                artifact.failures().is_empty(),
                native.execution_errors().is_empty(),
                "{source}"
            );
            assert_eq!(
                artifact.findings().len(),
                native.findings().len(),
                "{source}"
            );
            for (actual, expected) in artifact.findings().iter().zip(native.findings()) {
                assert_eq!(actual.message, expected.message);
                assert_eq!(actual.primary().span, expected.primary().span);
                assert_eq!(actual.primary().structured, expected.primary().structured);
                assert_eq!(actual.fragments().len(), 2);
                let execution::RelatedLocation::Structured { span, address } = &expected.related[0]
                else {
                    panic!("expected structured related evidence");
                };
                assert_eq!(&actual.fragments()[1].span, span);
                assert_eq!(actual.fragments()[1].structured.as_ref(), Some(address));
                let mut text = Vec::new();
                omnicaliber_core::reporting::write_run(
                    &mut text,
                    &worker,
                    omnicaliber_core::reporting::FindingFilter::default(),
                    omnicaliber_core::reporting::Detail::Readable,
                )
                .unwrap();
                assert!(
                    String::from_utf8(text)
                        .unwrap()
                        .contains("field \"/upper\"")
                );
                assert_eq!(
                    actual.fragments()[1]
                        .structured
                        .as_ref()
                        .unwrap()
                        .field_pointer,
                    "/upper"
                );
            }
        }
    }
}

#[tokio::test]
async fn unsupported_capabilities_and_invalid_selectors_fail_preflight() {
    for requires in [
        json!(["headings@2"]),
        json!(["unknown@1"]),
        json!([]),
        json!(["headings@1", "prose"]),
    ] {
        let fixture = Fixture::new("heading-increment");
        fixture.edit("facts.json", |v| {
            v["rules"]["heading-increment"]["requires"] = requires;
        });
        assert!(
            common::Checker::load(common::opt_in_registry(), &fixture.0.join("policy.json"))
                .err()
                .unwrap()
                .contains("unsupported capability")
        );
    }
    let fixture = Fixture::new("date-interval");
    fixture.edit("facts.json", |v| {
        v["rules"]["date-interval"]["inputs"]["document"]["fields"]["lower"] = json!("$[");
    });
    assert!(
        common::Checker::load(common::opt_in_registry(), &fixture.0.join("policy.json")).is_err()
    );
    let fixture = Fixture::new("heading-increment");
    assert!(
        fixture
            .host()
            .run(
                &[fixture.0.join("unread.json")],
                &["facts/heading-increment".into()],
                true,
                &Cancellation::default()
            )
            .await
            .unwrap_err()
            .contains("needs omnicaliber/headings@1")
    );
}

#[tokio::test]
async fn malformed_results_and_invalid_evidence_fail_even_when_clean() {
    for edit in [
        "result['inputs']['document']['identity']='different projection'",
        "result['inputs']['document']['snapshot']['digest']='wrong'",
        "result['inputs']['document']['capability']='structured-fields@1'",
        "result['inputs']['document']['capability']='headings@2'",
        "del result['inputs']['document']['snapshot']",
        "result['extra']=True",
        "result['findings']=[{'facts':[], 'message':'bad'}]",
        "result['findings']=[{'facts':[ref('unknown')], 'message':'bad'}]",
        "result['findings']=[{'facts':[ref('0')], 'message':'bad', 'span':{'start':0,'end':1}}]",
    ] {
        let fixture = Fixture::new("heading-increment");
        fixture.response(edit);
        let report = fixture.run("input.md", "# First\n### Jump\n").await;
        assert_eq!(report.gate(), Gate::Error, "{edit}");
        assert_eq!(report.artifacts()[0].completed(), [""; 0]);
    }
}

#[tokio::test]
async fn extraction_failure_does_not_invoke_worker_or_certify_clean() {
    let fixture = Fixture::new("date-interval");
    fixture.response("raise RuntimeError('worker must not run')");
    for source in ["{", r#"{"lower":[],"upper":"2026-01-01"}"#] {
        let report = fixture.run("input.json", source).await;
        assert_eq!(report.gate(), Gate::Error);
        assert!(
            !report.artifacts()[0].failures()[0]
                .message
                .contains("worker must not run")
        );
    }
}

#[tokio::test]
async fn structural_worker_uses_existing_deadline_and_cancellation() {
    let fixture = Fixture::new("heading-increment");
    fixture.response("import time\ntime.sleep(10)");
    fixture.edit("policy.json", |v| {
        v["plugins"][0]["timeout_seconds"] = json!(1);
    });
    let report = fixture.run("input.md", "# First\n").await;
    assert_eq!(report.gate(), Gate::Error);
    let cancel = Cancellation::default();
    cancel.cancel();
    let report = fixture
        .host()
        .run(&[fixture.0.join("input.md")], &[], false, &cancel)
        .await
        .unwrap();
    assert_eq!(report.gate(), Gate::Error);
    assert!(
        report.artifacts()[0].failures()[0]
            .message
            .contains("cancelled")
    );
}

#[tokio::test]
async fn independent_prose_findings_survive_structural_failure() {
    let fixture = Fixture::new("heading-increment");
    fixture.edit("facts.json", |v| {
        v["rules"]["prose"] = json!({"requires":["prose"],"options_schema":{"type":"object"}});
    });
    fixture.edit("policy.json", |v| v["rules"]["facts/prose"] = json!({}));
    fs::write(fixture.0.join("facts.py"), r"import json, sys
r = json.loads(sys.stdin.readline())
response = {'protocol': 2, 'request': r['request'], 'id': 'facts', 'version': '1.0.0'}
if r['operation'] == 'check':
    assert set(r) == {'protocol', 'request', 'operation', 'root', 'path', 'checks', 'prose', 'snapshot'}
    response['export'] = r['checks'][0]['export']
    response['result'] = {'findings': [{'location': {'kind': 'prose', 'span': {'start': 0, 'end': 1}}, 'message': 'retained prose finding'}]}
else:
    assert 'prose' not in r and 'source' not in r
    response['export'] = r['export']
    response['error'] = 'structural failure'
print(json.dumps(response))
").unwrap();
    let report = fixture.run("input.md", "# First\n### Jump\n").await;
    assert_eq!(report.gate(), Gate::Error);
    assert_eq!(report.artifacts()[0].findings().len(), 1);
    assert_eq!(report.artifacts()[0].completed(), ["facts/prose"]);
    assert_eq!(report.artifacts()[0].failures().len(), 1);
}

#[tokio::test]
async fn selected_scalars_preserve_types_exact_numbers_absence_and_original_addresses() {
    let fixture = Fixture::new("date-interval");
    fixture.edit("facts.json", |v| v["rules"]["date-interval"]["inputs"]["document"]["fields"] = json!({
        "precise":"$.precise", "null":"$.null", "absent":"$.missing", "text":"$['a/b~c']", "boolean":"$.boolean"
    }));
    fixture.response(
        r"fields={f['id']: f for f in f['fields']}
assert fields['precise']['value'] == {'kind':'decimal','value':'9007199254740992.00000001'}
assert fields['null']['value'] == {'kind':'null'}
assert fields['absent']['value'] == {'kind':'missing'} and 'location' not in fields['absent']
assert fields['text']['value'] == {'kind':'string','value':'café'}
assert fields['text']['location']['pointer'] == '/a~1b~0c'
assert fields['boolean']['value'] == {'kind':'boolean','value':True}
result['findings']=[{'facts':[ref('text'),ref('precise')],'message':'selected values'}]",
    );
    let source = r#"{"precise":9007199254740992.00000001,"null":null,"a/b~c":"\u0063\u0061\u0066\u00e9","boolean":true,"unrequested":[1,2]}"#;
    let report = fixture.run("input.json", source).await;
    assert_eq!(
        report.gate(),
        Gate::Findings,
        "{:?}",
        report.artifacts()[0].failures()
    );
    assert_eq!(
        report.artifacts()[0].findings()[0].primary().excerpt,
        r#""\u0063\u0061\u0066\u00e9""#
    );
}

#[tokio::test]
async fn yaml_implicit_null_is_a_present_fact_and_alias_precision_survives() {
    let fixture = Fixture::new("date-interval");
    fixture.response(
        r"fields = {item['id']: item for item in f['fields']}
assert fields['lower']['value'] == {'kind': 'null'}
assert 'location' in fields['lower']
assert fields['upper']['value'] == {'kind': 'string', 'value': '2026-12-04'}
assert fields['upper']['location']['coarse'] is True
result['findings'] = [{'facts': [ref('upper')], 'message': 'alias evidence'}]",
    );
    let report = fixture
        .run(
            "input.yaml",
            "date: &date '2026-12-04'\nlower:\nupper: *date\n",
        )
        .await;
    assert_eq!(
        report.gate(),
        Gate::Findings,
        "{:?}",
        report.artifacts()[0].failures()
    );
    assert!(
        report.artifacts()[0].findings()[0]
            .primary()
            .structured
            .as_ref()
            .unwrap()
            .coarse
    );
    assert_eq!(
        report.artifacts()[0].findings()[0]
            .primary()
            .evidence
            .precision(),
        omnicaliber_core::artifacts::evidence::Precision::Coarse
    );
}

#[tokio::test]
async fn ambiguous_selectors_and_missing_evidence_cannot_be_clean() {
    let fixture = Fixture::new("date-interval");
    fixture.edit("facts.json", |v| {
        v["rules"]["date-interval"]["inputs"]["document"]["fields"]["lower"] = json!("$.*");
    });
    let report = fixture.run("input.json", r#"{"lower":1,"upper":2}"#).await;
    assert_eq!(report.gate(), Gate::Error);
    assert!(
        report.artifacts()[0].failures()[0]
            .message
            .contains("multiple")
    );
    fixture.edit("facts.json", |v| {
        v["rules"]["date-interval"]["inputs"]["document"]["fields"]["lower"] = json!("$.lower");
    });
    fixture.response(
        "result['findings']=[{'facts':[ref('lower')],'message':'invented missing evidence'}]",
    );
    let report = fixture.run("input.json", "{}").await;
    assert_eq!(report.gate(), Gate::Error);
    assert!(
        report.artifacts()[0].failures()[0]
            .message
            .contains("absent fact evidence")
    );
}

#[tokio::test]
async fn malformed_findings_preserve_valid_siblings_but_identity_failure_invalidates_all() {
    let fixture = Fixture::new("heading-increment");
    let findings = "result['findings']=[{'facts':[ref(f['headings'][1]['id']),ref(f['headings'][0]['id'])],'message':'valid finding','code':'order'}, {'facts':[ref('unknown')],'message':'bad evidence'}, {'message':'missing facts'}]";
    fixture.response(findings);
    let report = fixture.run("input.md", "# First\n### Jump\n").await;
    let artifact = &report.artifacts()[0];
    assert_eq!(report.gate(), Gate::Error);
    assert_eq!(artifact.findings().len(), 1);
    assert_eq!(artifact.findings()[0].message, "valid finding");
    assert_eq!(
        artifact.findings()[0].finding_code.as_deref(),
        Some("order")
    );
    let failures: Vec<_> = artifact.failures().iter().map(|f| &f.message).collect();
    assert_eq!(
        failures,
        [
            "findings[1] (\"bad evidence\"): unknown or absent fact evidence",
            "findings[2] (\"missing facts\"): missing field `facts`",
        ]
    );
    assert_eq!(artifact.completed(), [""; 0]);
    fixture.response(&format!(
        "{findings}\nresult['inputs']['document']['identity']='stale'"
    ));
    let report = fixture.run("input.md", "# First\n### Jump\n").await;
    assert_eq!(report.gate(), Gate::Error);
    assert!(report.artifacts()[0].findings().is_empty());
}

#[tokio::test]
async fn named_projections_keep_colliding_ids_separate_and_preserve_failures() {
    let fixture = Fixture::new("sale-price");
    for (file, source) in [
        (
            "input.json",
            r#"{"pricing":{"regular":24.99,"sale":29.99}}"#,
        ),
        ("input.yaml", "pricing:\n  regular: 24.99\n  sale: 29.99\n"),
    ] {
        let report = fixture.run(file, source).await;
        assert_eq!(
            report.gate(),
            Gate::Findings,
            "{:?}",
            report.artifacts()[0].failures()
        );
        let fragments = report.artifacts()[0].findings()[0].fragments();
        assert_eq!(fragments.len(), 2);
        assert_eq!(
            fragments[0].structured.as_ref().unwrap().field_pointer,
            "/pricing/sale"
        );
        assert_eq!(
            fragments[1].structured.as_ref().unwrap().field_pointer,
            "/pricing/regular"
        );
    }
    fixture.edit("policy.json", |v| {
        v["rules"]["facts/date-interval"] = json!({});
    });
    let report = fixture
        .run(
            "input.json",
            r#"{"pricing":{"regular":[],"sale":29.99},"lower":"2026-12-04","upper":"2026-01-01"}"#,
        )
        .await;
    assert_eq!(report.gate(), Gate::Error);
    assert_eq!(
        report.artifacts()[0].completed(),
        ["facts/date-interval"],
        "{report:?}"
    );
    assert_eq!(report.artifacts()[0].findings().len(), 1);
    assert_eq!(report.artifacts()[0].failures().len(), 1);
}

#[tokio::test]
async fn named_inputs_preflight_every_dependency_and_validate_disabled_exports() {
    let fixture = Fixture::new("sale-price");
    fixture.edit("facts.json", |v| {
        v["rules"]["sale-price"]["inputs"]["outline"] =
            json!({"capability":"omnicaliber/headings@1"});
    });
    for extension in ["md", "json"] {
        assert!(
            fixture
                .host()
                .run(
                    &[fixture.0.join(format!("unread.{extension}"))],
                    &["facts/sale-price".into()],
                    true,
                    &Cancellation::default()
                )
                .await
                .unwrap_err()
                .contains("needs omnicaliber/")
        );
    }
    fixture.edit("policy.json", |v| v["rules"] = json!({}));
    fixture.edit("facts.json", |v| {
        v["rules"]["sale-price"]["inputs"]["regular"]["fields"]["value"] = json!("$[");
    });
    assert!(
        common::Checker::load(common::opt_in_registry(), &fixture.0.join("policy.json")).is_err()
    );
}

#[tokio::test]
async fn named_result_validation_preserves_siblings_but_rejects_stale_envelopes() {
    let fixture = Fixture::new("sale-price");
    for (edit, retained) in [
        (
            "result['findings'].append({'facts':[{'input':'regular','identity':inputs['sale']['identity'],'fact':'value'}], 'message':'wrong projection'})",
            1,
        ),
        (
            "result['findings'].append({'facts':[{'input':'unknown','identity':inputs['sale']['identity'],'fact':'value'}], 'message':'wrong input'})",
            1,
        ),
        (
            "result['findings'].append({'facts':[{'input':'regular','identity':inputs['regular']['identity'],'fact':'missing'}], 'message':'wrong fact'})",
            1,
        ),
        ("result['inputs']['regular']['identity']='stale'", 0),
        ("del result['inputs']['regular']", 0),
        ("result['inputs']['extra']=result['inputs']['regular']", 0),
    ] {
        fs::write(fixture.0.join("facts.py"), format!(r"import json, sys
r=json.loads(sys.stdin.readline())
assert list(r['inputs']) == ['regular', 'sale']
inputs=r['inputs']
assert inputs['regular']['identity'] != inputs['sale']['identity']
result={{'inputs':{{n:{{k:f[k] for k in ('identity','capability','snapshot')}} for n,f in inputs.items()}},'findings':[{{'message':'valid','facts':[{{'input':'regular','identity':inputs['regular']['identity'],'fact':'value'}}]}}]}}
{edit}
print(json.dumps({{'protocol':2,'request':r['request'],'export':r['export'],'id':'facts','version':'1.0.0','result':result}}))
")).unwrap();
        let report = fixture
            .run(
                "input.json",
                r#"{"pricing":{"regular":24.99,"sale":29.99}}"#,
            )
            .await;
        assert_eq!(report.gate(), Gate::Error, "{edit}");
        assert_eq!(report.artifacts()[0].findings().len(), retained, "{edit}");
        assert_eq!(report.artifacts()[0].completed(), [""; 0]);
    }
}

#[tokio::test]
async fn sale_prices_compare_exact_decimals_and_reject_missing_values() {
    let fixture = Fixture::new("sale-price");
    for (source, gate) in [
        (r#"{"pricing":{"regular":24.99,"sale":19.99}}"#, Gate::Clean),
        (
            r#"{"pricing":{"regular":24.99,"sale":24.99}}"#,
            Gate::Findings,
        ),
        (
            r#"{"pricing":{"regular":9007199254740992.00000002,"sale":9007199254740992.00000001}}"#,
            Gate::Clean,
        ),
        (r#"{"pricing":{"regular":24.99}}"#, Gate::Error),
        (r#"{"pricing":{"regular":24.99,"sale":null}}"#, Gate::Error),
        (
            r#"{"pricing":{"regular":24.99,"sale":"19.99"}}"#,
            Gate::Error,
        ),
        (r#"{"pricing":{"regular":24.99,"sale":-1}}"#, Gate::Error),
    ] {
        let report = fixture.run("input.json", source).await;
        assert_eq!(report.gate(), gate, "{source}");
    }
}

#[tokio::test]
async fn named_headings_support_complete_empty_inputs_and_ground_evidence() {
    let fixture = Fixture::new("heading-increment");
    fixture.edit("facts.json", |v| {
        v["rules"]["heading-increment"] = json!({"requires":["omnicaliber/fact-inputs@1"],"inputs":{"outline":{"capability":"omnicaliber/headings@1"}},"options_schema":{}});
    });
    fs::write(fixture.0.join("facts.py"), r"import json,sys
r=json.loads(sys.stdin.readline())
f=r['inputs']['outline']
assert f['complete'] is True
assert f['capability'] == 'omnicaliber/headings@1'
findings=[]
if f['headings']:
    findings=[{'message':'heading','facts':[{'input':'outline','identity':f['identity'],'fact':f['headings'][0]['id']}]}]
result={'inputs':{'outline':{k:f[k] for k in ('identity','capability','snapshot')}},'findings':findings}
print(json.dumps({'protocol':2,'request':r['request'],'export':r['export'],'id':'facts','version':'1.0.0','result':result}))
").unwrap();
    assert_eq!(
        fixture.run("input.md", "No headings").await.gate(),
        Gate::Clean
    );
    let report = fixture.run("input.md", "# Heading\n").await;
    assert_eq!(report.gate(), Gate::Findings);
    assert!(
        report.artifacts()[0].findings()[0]
            .primary()
            .excerpt
            .contains("Heading")
    );
}

#[tokio::test]
async fn email_addresses_reach_workers_with_labels_evidence_and_gaps() {
    let fixture = Fixture::new("heading-increment");
    fixture.edit("facts.json", |v| {
        v["rules"]["heading-increment"] = json!({"requires":["omnicaliber/fact-inputs@1"],"inputs":{"document":{"capability":"omnicaliber/email-addresses@1"}},"options_schema":{}});
    });
    fixture.response(
        "result['findings']=[{'message':' '.join([a['form'], a['context'], a['address'], str(a['valid']), str(f['complete'])]), 'facts':[ref(a['id'])]} for a in f['addresses']]",
    );
    for (name, source, expected) in [
        (
            "input.md",
            "<a@example.com> `b@example.com` [x](mailto:c@)\n",
            &[
                ("autolink prose a@example.com True True", "<a@example.com>"),
                ("text code b@example.com True True", "b@example.com"),
                ("mailto prose c@ False True", "[x](mailto:c@)"),
            ][..],
        ),
        (
            "input.html",
            "<a href='mailto:a@example.com'>x</a>",
            &[(
                "mailto prose a@example.com True True",
                "href='mailto:a@example.com'",
            )],
        ),
        ("input.md", "No addresses\n", &[]),
    ] {
        let report = fixture.run(name, source).await;
        assert_eq!(report.completion(), Completion::Complete, "{report:?}");
        let found: Vec<_> = report.artifacts()[0]
            .findings()
            .iter()
            .map(|finding| (finding.message.as_str(), finding.primary().excerpt.as_str()))
            .collect();
        assert_eq!(found, expected, "{name}");
    }

    let source = "a@example.com\n\n<a href={`mailto:${who}`}>us</a>\n";
    let report = fixture.run("input.mdx", source).await;
    assert_eq!(report.completion(), Completion::Partial);
    let artifact = &report.artifacts()[0];
    assert_eq!(
        artifact.findings()[0].message,
        "text prose a@example.com True False"
    );
    let failure = serde_json::to_string(artifact).unwrap();
    assert!(failure.contains("document/3:1: inconclusive"), "{failure}");
}

#[test]
fn named_manifest_rejects_unknown_versions_empty_inputs_and_invalid_requirements() {
    for edit in [
        json!({"requires":["omnicaliber/fact-inputs@2"],"inputs":{},"options_schema":{}}),
        json!({"requires":["omnicaliber/fact-inputs@1"],"inputs":{},"options_schema":{}}),
        json!({"requires":["headings@1"],"inputs":{"x":{"capability":"omnicaliber/headings@1"}},"options_schema":{}}),
        json!({"requires":["omnicaliber/fact-inputs@1"],"inputs":{"x":{"capability":"other/headings@1"}},"options_schema":{}}),
        json!({"requires":["omnicaliber/fact-inputs@1"],"inputs":{"x":{"capability":"omnicaliber/structured-fields@2","fields":{"value":"$.x"}}},"options_schema":{}}),
    ] {
        let fixture = Fixture::new("sale-price");
        fixture.edit("facts.json", |v| v["rules"]["sale-price"] = edit);
        assert!(
            common::Checker::load(common::opt_in_registry(), &fixture.0.join("policy.json"))
                .is_err()
        );
    }
}

fn planning_fixture(export: &str) -> Fixture {
    let fixture = Fixture::new("date-interval");
    let examples = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/plugins");
    for file in [
        "planning.json",
        "planning.py",
        "release.json",
        "marketplace.json",
    ] {
        fs::copy(examples.join(file), fixture.0.join(file)).unwrap();
    }
    let options = if export == "release-readiness" {
        json!({"environments": ["production_us", "production_eu"]})
    } else {
        json!({"markets": {"us": "0.20", "eu": "0.25"}})
    };
    fixture.edit("policy.json", |policy| {
        policy["plugins"]
            .as_array_mut()
            .unwrap()
            .push(json!({"manifest":"planning.json", "version":"1.0.0"}));
        policy["rules"] = json!({format!("planning/{export}"): {"options": options}});
    });
    fixture
}

fn plan_response(fixture: &Fixture, edit: &str) {
    fs::rename(
        fixture.0.join("planning.py"),
        fixture.0.join("planning_worker.py"),
    )
    .unwrap();
    fs::write(
        fixture.0.join("planning.py"),
        format!(
            r#"import json, sys
from planning_worker import handle
request = json.loads(sys.stdin.readline())
result = handle(request)
{edit}
print(json.dumps({{"protocol":2,"request":request["request"],"export":request["export"],"id":"planning","version":"1.0.0","result":result}}))
"#
        ),
    )
    .unwrap();
}

#[tokio::test]
async fn planned_domain_examples_report_grounded_findings_and_pass_corrected_records() {
    for (export, file, count) in [
        ("release-readiness", "release.json", 2),
        ("marketplace-margin", "marketplace.json", 1),
    ] {
        let fixture = planning_fixture(export);
        let source = fs::read_to_string(fixture.0.join(file)).unwrap();
        let report = fixture.run("input.json", &source).await;
        let artifact = &report.artifacts()[0];
        assert!(artifact.failures().is_empty(), "{:?}", artifact.failures());
        assert_eq!(artifact.findings().len(), count);
        assert!(
            artifact
                .findings()
                .iter()
                .all(|finding| finding.fragments().len() >= 2)
        );
        let mut corrected: Value = serde_json::from_str(&source).unwrap();
        if export == "release-readiness" {
            corrected["environments"]["production_eu"]["tested_build"] =
                corrected["release"]["build"].clone();
            corrected["environments"]["production_eu"]["approval_expires"] = json!("2026-12-12");
        } else {
            corrected["markets"]["eu"]["price"] = json!(150);
        }
        let report = fixture.run("input.json", &corrected.to_string()).await;
        assert!(report.artifacts()[0].failures().is_empty());
        assert!(report.artifacts()[0].findings().is_empty());
        assert_eq!(report.artifacts()[0].completed().len(), 1);
    }
}

#[tokio::test]
async fn bad_plans_fail_before_evaluation_and_preserve_independent_findings() {
    for edit in [
        "result['requests'][0]['capability'] = 'omnicaliber/structured-fields@999'",
        "result['requests'][0]['capability'] = 'third-party/fields@1'",
        "result['requests'][0] = {'name':'headings','capability':'omnicaliber/headings@1','fields':{}}",
        "result['requests'].append(result['requests'][0])",
        "result['requests'][0]['name'] = 'bad/name'",
        "result['requests'][0]['fields']['price'] = '$['",
        "result['requests'][0]['fields'] = {str(i): '$.x' for i in range(129)}",
        "result['requests'][0]['fields']['price'] = '$.' + 'x' * 16384",
        "result['requests'] = result['requests'] * 17",
        "result['requests'] = []",
        "result['unexpected'] = True",
        "result['request_identity'] = 'stale'",
    ] {
        let fixture = planning_fixture("marketplace-margin");
        fixture.edit("policy.json", |policy| {
            policy["rules"]["facts/date-interval"] = json!({});
        });
        plan_response(
            &fixture,
            &format!(
                "if request['operation'] == 'plan-inputs@1':\n    {edit}\nelse:\n    raise RuntimeError('evaluation must not run')"
            ),
        );
        let report = fixture
            .run(
                "input.json",
                r#"{"lower":"2026-12-20","upper":"2026-12-10"}"#,
            )
            .await;
        assert_eq!(report.artifacts()[0].findings().len(), 1, "{edit}");
        assert_eq!(report.artifacts()[0].failures().len(), 1, "{edit}");
        assert!(
            !report.artifacts()[0].failures()[0]
                .message
                .contains("evaluation must not run"),
            "{edit}"
        );
        assert_eq!(
            report.artifacts()[0].completed(),
            ["facts/date-interval"],
            "{report:?}"
        );
        assert_eq!(report.gate(), Gate::Error);
    }
}

#[tokio::test]
async fn planned_evaluation_rejects_stale_plan_and_projection_identities() {
    for edit in [
        "result['plan'] = 'stale'",
        "del result['plan']",
        "result['inputs']['eu']['identity'] = result['inputs']['us']['identity']",
        "result['inputs']['eu']['snapshot']['digest'] = 'stale'",
        "result['findings'][0]['facts'][0]['identity'] = 'stale'",
    ] {
        let fixture = planning_fixture("marketplace-margin");
        plan_response(
            &fixture,
            &format!("if request['operation'] == 'check-inputs@1':\n    {edit}"),
        );
        let source = fs::read_to_string(fixture.0.join("marketplace.json")).unwrap();
        let report = fixture.run("input.json", &source).await;
        assert_eq!(report.gate(), Gate::Error, "{edit}");
        assert_eq!(report.artifacts()[0].completed(), [""; 0]);
        assert!(report.artifacts()[0].findings().is_empty());
    }
}

#[tokio::test]
async fn planned_extraction_failures_and_missing_values_do_not_pass() {
    for value in [json!([]), json!(null), json!("wrong type")] {
        let fixture = planning_fixture("marketplace-margin");
        let mut source: Value =
            serde_json::from_str(&fs::read_to_string(fixture.0.join("marketplace.json")).unwrap())
                .unwrap();
        source["markets"]["eu"]["price"] = value;
        let report = fixture.run("input.json", &source.to_string()).await;
        assert_eq!(report.gate(), Gate::Error);
        assert_eq!(report.artifacts()[0].completed(), [""; 0]);
    }
    let fixture = planning_fixture("marketplace-margin");
    let report = fixture.run("input.json", "{}").await;
    assert_eq!(report.gate(), Gate::Error);
}

#[tokio::test]
async fn configured_selectors_reuse_one_export_for_json_and_yaml() {
    let fixture = Fixture::new("date-interval");
    fixture.edit("policy.json", |policy| {
        policy["rules"]["facts/date-interval"]["projections"] = json!({"document":{"lower":"$.campaign.start","upper":"$.campaign.end"}});
        policy["overrides"] = json!([{"files":["**/*.yaml"],"rules":{"facts/date-interval":{"projections":{"document":{"lower":"$.term.begin","upper":"$.term.finish"}}}}}]);
    });
    for (file, source) in [
        (
            "campaign.json",
            r#"{"campaign":{"start":"2026-12-20","end":"2026-12-10"}}"#,
        ),
        (
            "subscription.yaml",
            "term:\n  begin: '2026-12-20'\n  finish: '2026-12-10'\n",
        ),
    ] {
        let report = fixture.run(file, source).await;
        assert!(
            report.artifacts()[0].failures().is_empty(),
            "{:?}",
            report.artifacts()[0].failures()
        );
        assert_eq!(report.artifacts()[0].findings().len(), 1);
        assert_eq!(
            report.artifacts()[0].findings()[0].primary().excerpt,
            "\"2026-12-20\"".replace('"', if file.ends_with("yaml") { "'" } else { "\"" })
        );
    }
}

#[test]
fn invalid_projections_fail_loading_even_for_disabled_rules() {
    for projections in [
        json!({"document":{"lower":"$[","upper":"$.upper"}}),
        json!({"document":{"lower":"$.lower"}}),
        json!({"document":{"lower":"$.lower","upper":"$.upper","extra":"$.extra"}}),
        json!({"unknown":{"lower":"$.lower","upper":"$.upper"}}),
    ] {
        let fixture = Fixture::new("date-interval");
        fixture.edit("policy.json", |policy| {
            policy["rules"]["facts/date-interval"] =
                json!({"enabled": false, "projections": projections});
        });
        assert!(
            common::Checker::load(common::opt_in_registry(), &fixture.0.join("policy.json"))
                .is_err()
        );
    }
}

#[tokio::test]
async fn planning_timeout_cancellation_and_duplicate_wire_keys_fail_closed() {
    let fixture = planning_fixture("marketplace-margin");
    fs::write(
        fixture.0.join("planning.py"),
        "import time\ntime.sleep(10)\n",
    )
    .unwrap();
    fixture.edit("policy.json", |policy| {
        policy["plugins"][1]["timeout_seconds"] = json!(1);
    });
    let report = fixture.run("input.json", "{}").await;
    assert_eq!(report.gate(), Gate::Error);
    assert!(
        report.artifacts()[0].failures()[0]
            .message
            .contains("timed out")
    );
    let cancellation = Cancellation::default();
    cancellation.cancel();
    let report = fixture
        .host()
        .run(&[fixture.0.join("input.json")], &[], false, &cancellation)
        .await
        .unwrap();
    assert_eq!(report.gate(), Gate::Error);
    fs::write(fixture.0.join("planning.py"), "print('{\"protocol\":2,\"request\":1,\"export\":\"marketplace-margin\",\"id\":\"planning\",\"version\":\"1.0.0\",\"result\":{\"request_identity\":\"x\",\"request_identity\":\"y\",\"requests\":[]}}')").unwrap();
    fixture.edit("policy.json", |policy| {
        policy["plugins"][1]["timeout_seconds"] = json!(30);
    });
    let report = fixture.run("input.json", "{}").await;
    assert!(
        report.artifacts()[0].failures()[0]
            .message
            .contains("duplicate object key")
    );
}

#[tokio::test]
async fn input_planning_cancels_in_flight_during_cost_estimates_and_checks() {
    let fixture = planning_fixture("marketplace-margin");
    fs::write(fixture.0.join("planning.py"), "from pathlib import Path\nimport time\nPath(__file__).with_suffix('.started').touch()\ntime.sleep(10)\n").unwrap();
    let path = fixture.0.join("input.json");
    let host = fixture.host();
    for planning in [true, false] {
        let _ = fs::remove_file(fixture.0.join("planning.started"));
        fs::write(&path, "{}").unwrap();
        let cancellation = Cancellation::default();
        let cancel = async {
            for _ in 0..1000 {
                if fixture.0.join("planning.started").exists() {
                    cancellation.cancel();
                    return;
                }
                tokio::time::sleep(std::time::Duration::from_millis(5)).await;
            }
            panic!("worker did not start");
        };
        let paths = std::slice::from_ref(&path);
        let (report, ()) = tokio::join!(host.run(paths, &[], planning, &cancellation), cancel);
        let report = report.unwrap();
        assert_eq!(report.gate(), Gate::Error);
        assert!(
            report.artifacts()[0].failures()[0]
                .message
                .contains("cancelled")
        );
    }
}

#[tokio::test]
async fn planning_bounds_source_output_and_preserves_valid_sibling_findings() {
    let fixture = planning_fixture("marketplace-margin");
    fixture.edit("policy.json", |policy| {
        policy["source_memory_mib"] = json!(1);
    });
    let report = fixture.run("input.json", &" ".repeat(1_048_577)).await;
    let failures = report.artifacts()[0].failures();
    assert!(
        failures
            .iter()
            .any(|failure| failure.message.contains("source_memory_mib")),
        "{failures:?}"
    );
    fs::write(
        fixture.0.join("planning.py"),
        "print('x' * (8 * 1024 * 1024 + 1))\n",
    )
    .unwrap();
    let report = fixture.run("input.json", "{}").await;
    assert_eq!(report.gate(), Gate::Error);
    assert!(!report.artifacts()[0].failures().is_empty());

    let fixture = planning_fixture("marketplace-margin");
    plan_response(
        &fixture,
        "if request['operation'] == 'check-inputs@1':\n    result['findings'].append({'message':'bad reference','facts':[{'input':'eu','identity':'stale','fact':'price'}]})",
    );
    let source = fs::read_to_string(fixture.0.join("marketplace.json")).unwrap();
    let report = fixture.run("input.json", &source).await;
    assert_eq!(report.gate(), Gate::Error);
    assert_eq!(report.artifacts()[0].findings().len(), 1);
    assert_eq!(report.artifacts()[0].failures().len(), 1);
    assert_eq!(report.artifacts()[0].completed(), [""; 0]);
}

#[tokio::test]
async fn changing_policy_selectors_invalidates_prior_projection_identity() {
    let fixture = Fixture::new("date-interval");
    fixture.edit("policy.json", |policy| {
        policy["rules"]["facts/date-interval"]["projections"] =
            json!({"document":{"lower":"$.other.lower","upper":"$.other.upper"}});
    });
    fixture.response("result['inputs']['document']['identity'] = 'old-projection'");
    let report = fixture
        .run(
            "input.json",
            r#"{"other":{"lower":"2026-12-10","upper":"2026-12-20"}}"#,
        )
        .await;
    assert_eq!(report.gate(), Gate::Error);
    assert_eq!(report.artifacts()[0].completed(), [""; 0]);
}

#[tokio::test]
async fn planning_discovery_distinguishes_vocabulary_from_custom_adapter_support() {
    let fixture = planning_fixture("marketplace-margin");
    fixture.edit("planning.json", |manifest| {
        manifest["adapters"] = json!({"custom":{"provides":["prose"],"options_schema":{"type":"object","additionalProperties":false}}});
    });
    fixture.edit("policy.json", |policy| {
        policy["formats"] = json!({"record":{"id":"planning/custom","options":{}}});
    });
    fs::write(fixture.0.join("planning.py"), r"import json, sys
request = json.loads(sys.stdin.readline())
assert request['operation'] == 'plan-inputs@1'
assert {item['capability'] for item in request['capabilities']} >= {'omnicaliber/headings@1', 'omnicaliber/structured-fields@1'}
assert {item['capability'] for item in request['capabilities'] if item['supported']} == {'omnicaliber/source-text@1'}
print(json.dumps({'protocol':2,'request':request['request'],'export':request['export'],'id':'planning','version':'1.0.0','result':{
    'request_identity':request['request_identity'],
    'requests':[{'name':'record','capability':'omnicaliber/structured-fields@1','fields':{'value':'$.value'}}]
}}))
").unwrap();
    let report = fixture.run("input.record", r#"{"value":10}"#).await;
    assert_eq!(report.gate(), Gate::Error);
    assert!(
        report.artifacts()[0].failures()[0]
            .message
            .contains("adapter lacks requested capability")
    );
}

fn code_first_fixture(case: &str) -> Fixture {
    let fixture = Fixture::new("date-interval");
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let examples = root.join("examples/plugins");
    for file in [
        "code_first.py",
        "code-first.json",
        "release.json",
        "marketplace.json",
        "suppliers.json",
    ] {
        fs::copy(examples.join(file), fixture.0.join(file)).unwrap();
    }
    fs::copy(
        examples.join(format!("code-first-{case}-policy.json")),
        fixture.0.join("policy.json"),
    )
    .unwrap();
    fixture
}

#[tokio::test]
async fn code_first_business_checks_keep_evidence_and_pass_corrected_records() {
    for (case, file) in [
        ("deployment", "release.json"),
        ("commerce", "marketplace.json"),
        ("supplier", "suppliers.json"),
    ] {
        let fixture = code_first_fixture(case);
        let source = fs::read_to_string(fixture.0.join(file)).unwrap();
        let report = fixture.run("input.json", &source).await;
        let artifact = &report.artifacts()[0];
        assert!(artifact.failures().is_empty(), "{:?}", artifact.failures());
        assert_eq!(artifact.completed().len(), 2);
        assert_eq!(artifact.findings().len(), 2, "{case}");
        assert!(
            artifact
                .findings()
                .iter()
                .all(|finding| !finding.fragments().is_empty())
        );
        let mut corrected: Value = serde_json::from_str(&source).unwrap();
        match case {
            "deployment" => {
                corrected["environments"]["production_eu"]["tested_build"] =
                    corrected["release"]["build"].clone();
                corrected["environments"]["production_eu"]["approval_expires"] =
                    json!("2027-01-01");
            }
            "commerce" => {
                corrected["markets"]["eu"]["price"] = json!(150);
                corrected["markets"]["eu"]["fee_rate"] = json!(0.15);
            }
            _ => {
                corrected["suppliers"]["south"] = corrected["suppliers"]["north"].clone();
            }
        }
        let report = fixture.run("input.json", &corrected.to_string()).await;
        assert!(report.artifacts()[0].failures().is_empty());
        assert!(report.artifacts()[0].findings().is_empty());
        assert_eq!(report.artifacts()[0].completed().len(), 2);
    }
}

#[tokio::test]
async fn code_first_missing_operand_preserves_other_rules_findings() {
    let fixture = code_first_fixture("supplier");
    let mut source: Value =
        serde_json::from_str(&fs::read_to_string(fixture.0.join("suppliers.json")).unwrap())
            .unwrap();
    for value in [Value::Null, json!("missing")] {
        source["suppliers"]["south"]["coverage"] = value;
        let report = fixture.run("input.json", &source.to_string()).await;
        let artifact = &report.artifacts()[0];
        assert_eq!(report.gate(), Gate::Error);
        assert_eq!(artifact.findings().len(), 1);
        assert_eq!(artifact.failures().len(), 1);
        assert_eq!(artifact.completed(), ["code-first/supplier-audit"]);
    }
    source["suppliers"]["south"]
        .as_object_mut()
        .unwrap()
        .remove("coverage");
    let report = fixture.run("input.json", &source.to_string()).await;
    assert_eq!(report.artifacts()[0].findings().len(), 1);
    assert_eq!(report.artifacts()[0].failures().len(), 1);
}

#[tokio::test]
async fn code_first_invalid_sibling_evidence_preserves_valid_findings() {
    let fixture = code_first_fixture("supplier");
    fs::rename(
        fixture.0.join("code_first.py"),
        fixture.0.join("business_rules.py"),
    )
    .unwrap();
    fs::write(fixture.0.join("code_first.py"), r"import json, sys
from business_rules import WORKER
from omnicaliber_worker import Facts, Rule
request = json.loads(sys.stdin.readline())
if request['operation'] == 'check-inputs@1' and request['export'] == 'supplier-insurance':
    rule = WORKER.rules[request['export']]
    prior = Facts(request['inputs'], rule.inputs(request['options']))
    def check(facts, options):
        rule.check(facts, options)
        facts.results.add(facts.finding('stale', prior.field('south', 'coverage')))
    WORKER.rules[request['export']] = Rule(rule.inputs, check)
print(json.dumps({'protocol':2,'request':request['request'],'export':request['export'],'id': 'code-first', 'version': '1.0.0', 'result': WORKER.handle(request)}))
").unwrap();
    let mut source: Value =
        serde_json::from_str(&fs::read_to_string(fixture.0.join("suppliers.json")).unwrap())
            .unwrap();
    for expected in [2, 0] {
        let report = fixture.run("input.json", &source.to_string()).await;
        let artifact = &report.artifacts()[0];
        assert_eq!(report.gate(), Gate::Error);
        assert_eq!(artifact.findings().len(), expected);
        assert_eq!(artifact.failures().len(), 1);
        assert_eq!(artifact.completed(), ["code-first/supplier-audit"]);
        assert!(
            serde_json::to_string(&artifact.failures())
                .unwrap()
                .contains("another invocation")
        );
        source["suppliers"]["south"] = source["suppliers"]["north"].clone();
    }
}

#[tokio::test]
async fn code_first_independent_markets_retain_mixed_results_in_reports() {
    let fixture = code_first_fixture("commerce");
    fixture.edit("policy.json", |policy| {
        for rule in ["margin-floor", "fee-ceiling"] {
            policy["rules"][format!("code-first/{rule}")]["options"]["markets"] = json!({
                "first": {"minimum_margin": "0.25", "maximum_fee": "0.18"},
                "invalid": {"minimum_margin": "0.25", "maximum_fee": "0.18"},
                "last": {"minimum_margin": "0.25", "maximum_fee": "0.18"}
            });
        }
    });
    let violating = json!({"price": 100, "unit_cost": 50, "fulfillment": 18, "fee_rate": 0.2});
    let mut invalid = violating.clone();
    invalid["fee_rate"] = json!(2);
    let source = json!({"markets": {"first": violating, "invalid": invalid, "last": violating}});
    let report = fixture.run("input.json", &source.to_string()).await;
    let artifact = &report.artifacts()[0];
    assert_eq!(report.gate(), Gate::Error);
    assert_eq!(
        report.completion(),
        execution::run_results::Completion::Partial
    );
    assert_eq!(artifact.completed(), [""; 0]);
    assert_eq!(artifact.findings().len(), 4);
    assert_eq!(artifact.failures().len(), 2);
    for failure in artifact.failures() {
        assert!(failure.message.contains("invalid:"), "{failure:?}");
    }
    for target in ["first", "last"] {
        assert_eq!(
            artifact
                .findings()
                .iter()
                .filter(|finding| finding.message.starts_with(target))
                .count(),
            2
        );
    }
    let mut text = Vec::new();
    omnicaliber_core::reporting::write_run(
        &mut text,
        &report,
        omnicaliber_core::reporting::FindingFilter::default(),
        omnicaliber_core::reporting::Detail::Readable,
    )
    .unwrap();
    let text = String::from_utf8(text).unwrap();
    assert!(text.contains("first: marketplace fee"));
    assert!(text.contains("last: fees and fulfillment"));
    assert!(text.contains("invalid:"));
    let json = serde_json::to_value(&report).unwrap();
    assert_eq!(json["gate"], "error");
    assert_eq!(json["completion"], "partial");
    assert_eq!(
        json["artifacts"][0]["findings"].as_array().unwrap().len(),
        4
    );
    assert_eq!(
        json["artifacts"][0]["failures"].as_array().unwrap().len(),
        2
    );
}

fn multi_artifact_fixture() -> Fixture {
    let fixture = code_first_fixture("commerce");
    let examples = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/plugins");
    for file in [
        "multi_artifact.py",
        "multi-artifact.json",
        "offer.json",
        "approved-catalog.json",
        "approved-costs.json",
    ] {
        fs::copy(examples.join(file), fixture.0.join(file)).unwrap();
    }
    fs::copy(
        examples.join("multi-artifact-policy.json"),
        fixture.0.join("policy.json"),
    )
    .unwrap();
    fixture
}

#[tokio::test]
async fn multi_artifact_offers_report_each_original_file_and_clean_dependencies() {
    let fixture = multi_artifact_fixture();
    let offer = fs::read_to_string(fixture.0.join("offer.json")).unwrap();
    let report = fixture.run("offer.json", &offer).await;
    assert_eq!(report.gate(), Gate::Findings);
    assert_eq!(report.artifacts()[0].findings().len(), 2);
    for finding in report.artifacts()[0].findings() {
        assert!(finding.fragments().len() >= 2);
        assert_eq!(finding.primary().source, "primary");
        assert!(finding.primary().path.is_none());
        assert_ne!(finding.primary().source, finding.fragments()[1].source);
        for fragment in finding.fragments() {
            let source = fragment
                .path
                .as_ref()
                .map_or_else(|| offer.clone(), |path| fs::read_to_string(path).unwrap());
            assert_eq!(fragment.excerpt, source[fragment.span.clone()]);
            assert_eq!(
                serde_json::to_value(&fragment.evidence).unwrap()["representation"]["original"],
                serde_json::to_value(omnicaliber_core::artifacts::evidence::Snapshot::new(
                    source.as_bytes()
                ))
                .unwrap()
            );
        }
    }
    let mut text = Vec::new();
    omnicaliber_core::reporting::write_run(
        &mut text,
        &report,
        omnicaliber_core::reporting::FindingFilter::default(),
        omnicaliber_core::reporting::Detail::Readable,
    )
    .unwrap();
    let text = String::from_utf8(text).unwrap();
    assert!(text.contains("approved-catalog.json"));
    assert!(text.contains("approved-costs.json"));
    let mut corrected: Value = serde_json::from_str(&offer).unwrap();
    corrected["unit_price"] = json!(120);
    let clean = fixture.run("offer.json", &corrected.to_string()).await;
    assert_eq!(clean.gate(), Gate::Clean);
    assert_eq!(clean.artifacts()[0].completed().len(), 2);
    for inputs in clean.artifacts()[0].inputs().values() {
        assert_eq!(inputs.len(), 2);
        assert!(
            inputs
                .values()
                .all(|input| input.snapshot.is_some() && input.error.is_none())
        );
    }
}

#[tokio::test]
async fn multi_artifact_missing_null_wrong_identity_and_stale_records_never_pass() {
    let fixture = multi_artifact_fixture();
    let offer = fs::read_to_string(fixture.0.join("offer.json")).unwrap();
    fs::remove_file(fixture.0.join("approved-costs.json")).unwrap();
    let report = fixture.run("offer.json", &offer).await;
    assert_eq!(report.gate(), Gate::Error);
    assert_eq!(report.artifacts()[0].findings().len(), 1);
    let missing = &report.artifacts()[0].inputs()["multi-artifact/margin-floor"]["costs"];
    assert!(missing.snapshot.is_none() && missing.error.is_some());
    fixture.edit("policy.json", |policy| {
        policy["rules"]
            .as_object_mut()
            .unwrap()
            .remove("multi-artifact/margin-floor");
    });
    for value in [Value::Null, json!([])] {
        fixture.edit("approved-catalog.json", |catalog| {
            catalog["minimum_price"] = value;
        });
        assert_eq!(fixture.run("offer.json", &offer).await.gate(), Gate::Error);
    }
    fixture.edit("approved-catalog.json", |catalog| {
        catalog.as_object_mut().unwrap().remove("minimum_price");
    });
    assert_eq!(fixture.run("offer.json", &offer).await.gate(), Gate::Error);
    fixture.edit("approved-catalog.json", |catalog| {
        catalog["minimum_price"] = json!(1);
        catalog["sku"] = json!("OTHER");
    });
    let report = fixture.run("offer.json", &offer).await;
    assert_eq!(report.gate(), Gate::Findings);
    assert!(
        report.artifacts()[0].findings()[0]
            .message
            .contains("sku differs")
    );
    fixture.edit("approved-catalog.json", |catalog| {
        catalog["sku"] = json!("SKU-42");
        catalog["valid_until"] = json!("2026-12-04");
    });
    let report = fixture.run("offer.json", &offer).await;
    assert_eq!(report.gate(), Gate::Findings);
    assert!(
        report.artifacts()[0].findings()[0]
            .message
            .contains("not effective")
    );
}

#[tokio::test]
async fn multi_artifact_capture_precedes_planning_and_reloads_on_next_run() {
    let fixture = multi_artifact_fixture();
    fixture.edit("policy.json", |policy| {
        policy["rules"]
            .as_object_mut()
            .unwrap()
            .remove("multi-artifact/margin-floor");
    });
    let worker = fixture.0.join("multi_artifact.py");
    let text = fs::read_to_string(&worker).unwrap();
    // Even a trusted worker changing a declared source during planning cannot
    // change the bytes used for this evaluation's facts or evidence.
    fs::write(&worker, text.replace("def price_inputs(_options: dict) -> dict[str, Scalars]:", "def price_inputs(_options: dict) -> dict[str, Scalars]:\n    from pathlib import Path\n    Path(__file__).with_name('approved-catalog.json').write_text('{\"sku\":\"SKU-42\",\"currency\":\"USD\",\"valid_from\":\"2026-12-01\",\"valid_until\":\"2026-12-31\",\"minimum_price\":1}')")).unwrap();
    let offer = fs::read_to_string(fixture.0.join("offer.json")).unwrap();
    let first = fixture.run("offer.json", &offer).await;
    assert_eq!(first.gate(), Gate::Findings);
    assert_eq!(
        first.artifacts()[0].findings()[0].fragments()[1].excerpt,
        "100"
    );
    let next = fixture.run("offer.json", &offer).await;
    assert_eq!(next.gate(), Gate::Clean);
    assert_ne!(
        first.artifacts()[0].inputs()["multi-artifact/price-floor"]["catalog"].snapshot,
        next.artifacts()[0].inputs()["multi-artifact/price-floor"]["catalog"].snapshot
    );
}

#[tokio::test]
async fn fixed_inputs_support_separate_sources_and_reject_unknown_roles() {
    let fixture = Fixture::new("sale-price");
    fixture.edit("facts.json", |manifest| {
        manifest["rules"]["sale-price"]["inputs"]["regular"]["source"] = json!("catalog");
    });
    fixture.edit("policy.json", |policy| {
        policy["sources"] = json!({"catalog":"catalog.yaml"});
    });
    fs::write(fixture.0.join("catalog.yaml"), "pricing:\n  regular: 10\n").unwrap();
    let report = fixture
        .run("offer.json", r#"{"pricing":{"sale":12}}"#)
        .await;
    assert_eq!(report.gate(), Gate::Findings);
    assert_eq!(report.artifacts()[0].findings().len(), 1);
    assert!(
        report.artifacts()[0].findings()[0]
            .fragments()
            .iter()
            .any(|f| f.source == "catalog")
    );
    fixture.edit("facts.json", |manifest| {
        manifest["rules"]["sale-price"]["inputs"]["regular"]["source"] = json!("unknown");
    });
    assert!(
        fixture
            .host()
            .run(
                &[fixture.0.join("offer.json")],
                &[],
                true,
                &Cancellation::default()
            )
            .await
            .unwrap_err()
            .contains("unknown source")
    );
}

#[tokio::test]
async fn large_projects_release_primary_buffers_between_evaluations() {
    let fixture = Fixture::new("sale-price");
    fixture.edit("policy.json", |policy| {
        policy["source_memory_mib"] = json!(2);
    });
    let source = format!(
        "{}{}",
        r#"{"pricing":{"regular":10,"sale":9}}"#,
        " ".repeat(900_000)
    );
    let paths: Vec<_> = (0..40)
        .map(|i| {
            let path = fixture.0.join(format!("{i}.json"));
            fs::write(&path, &source).unwrap();
            path
        })
        .collect();
    assert!(paths.len() * source.len() > 32 * 1_048_576);
    let report = fixture
        .host()
        .with_jobs(2)
        .run(&paths, &[], false, &Cancellation::default())
        .await
        .unwrap();
    assert_eq!(report.gate(), Gate::Clean);
    assert_eq!(report.artifacts().len(), paths.len());
    for (artifact, path) in report.artifacts().iter().zip(paths) {
        assert_eq!(artifact.path(), &path.display().to_string());
        assert_eq!(artifact.completed().len(), 1);
    }
}

#[cfg(unix)]
#[tokio::test]
async fn artifact_jobs_overlap_with_a_bounded_worker_count_and_ordered_results() {
    let fixture = Fixture::new("sale-price");
    fs::write(fixture.0.join("facts.py"), r"import fcntl, json, pathlib, sys, time
r = json.loads(sys.stdin.readline())
root = pathlib.Path(__file__).parent
name = int(pathlib.Path(r['inputs']['regular']['source']['path']).stem)
def count(delta):
    with (root / 'counts').open('a+') as f:
        fcntl.flock(f, fcntl.LOCK_EX)
        f.seek(0)
        state = json.loads(f.read() or '[0,0]')
        state[0] += delta
        state[1] = max(state)
        f.seek(0)
        f.truncate()
        f.write(json.dumps(state))
count(1)
(root / f'arrived-{name}').touch()
deadline = time.monotonic() + 5
while not (root / f'arrived-{name ^ 1}').exists():
    if time.monotonic() > deadline:
        raise RuntimeError('workers did not overlap')
    time.sleep(0.005)
count(-1)
print(json.dumps({'protocol':2,'request':r['request'],'export':r['export'],'id':'facts','version':'1.0.0','result':{'inputs':{name:{k:f[k] for k in ('identity','capability','snapshot')} for name,f in r['inputs'].items()},'findings':[]}}))
").unwrap();
    let paths: Vec<_> = (0..4)
        .map(|i| {
            let path = fixture.0.join(format!("{i}.json"));
            fs::write(&path, r#"{"pricing":{"regular":10,"sale":9}}"#).unwrap();
            path
        })
        .collect();
    let report = fixture
        .host()
        .with_jobs(2)
        .run(&paths, &[], false, &Cancellation::default())
        .await
        .unwrap();
    assert_eq!(report.gate(), Gate::Clean, "{report:?}");
    let counts: Value =
        serde_json::from_str(&fs::read_to_string(fixture.0.join("counts")).unwrap()).unwrap();
    assert_eq!(counts, json!([0, 2]));
    for (artifact, path) in report.artifacts().iter().zip(paths) {
        assert_eq!(artifact.path(), &path.display().to_string());
    }
}

#[tokio::test]
async fn repeated_scalar_selections_and_evidence_are_bounded_without_silent_truncation() {
    let fixture = Fixture::new("date-interval");
    fixture.edit("facts.json", |manifest| {
        manifest["rules"]["date-interval"]["inputs"]["document"]["fields"] =
            json!({"lower":"$.large","upper":"$.large"});
    });
    let source = json!({"large":"x".repeat(600_000)}).to_string();
    let report = fixture.run("input.json", &source).await;
    assert_eq!(report.gate(), Gate::Error);
    assert!(
        report.artifacts()[0].failures()[0]
            .message
            .contains("scalar projection exceeds")
    );
    fixture.edit("facts.json", |manifest| {
        manifest["rules"]["date-interval"]["inputs"]["document"]["fields"] =
            json!({"lower":"$.large"});
    });
    fixture.response(
        "result['findings']=[{'message':'repeat','facts':[ref('lower')]} for _ in range(20)]",
    );
    let report = fixture.run("input.json", &source).await;
    assert_eq!(report.gate(), Gate::Error);
    assert!(!report.artifacts()[0].findings().is_empty());
    assert!(report.artifacts()[0].findings().len() < 20);
    assert!(
        report.artifacts()[0]
            .failures()
            .iter()
            .all(|f| f.message.contains("excerpts exceed"))
    );
    assert_eq!(report.artifacts()[0].completed(), [""; 0]);
}

#[cfg(unix)]
#[tokio::test]
async fn declared_source_extensions_select_parsers_even_when_symlinks_target_other_names() {
    let fixture = multi_artifact_fixture();
    let offer = fixture.0.join("offer.json");
    let catalog = fixture.0.join("approved-catalog.json");
    let costs = fixture.0.join("approved-costs.json");
    for (alias, target) in [
        (&offer, "offer-blob"),
        (&catalog, "catalog-blob"),
        (&costs, "costs.md"),
    ] {
        let target = fixture.0.join(target);
        fs::rename(alias, &target).unwrap();
        std::os::unix::fs::symlink(&target, alias).unwrap();
    }
    let report = fixture
        .host()
        .run(&[offer], &[], false, &Cancellation::default())
        .await
        .unwrap();
    assert_eq!(report.gate(), Gate::Findings, "{report:?}");
    assert_eq!(report.artifacts()[0].findings().len(), 2);
    for finding in report.artifacts()[0].findings() {
        assert!(finding.primary().path.is_none());
    }
    assert!(
        report.artifacts()[0]
            .findings()
            .iter()
            .flat_map(omnicaliber_core::execution::run_results::Diagnostic::fragments)
            .any(|f| f
                .path
                .as_ref()
                .is_some_and(|path| path.ends_with("costs.md")))
    );
}

#[tokio::test]
async fn multi_megabyte_json_and_jsonld_can_supply_small_projections() {
    let fixture = Fixture::new("sale-price");
    let source = json!({"pricing":{"regular":10,"sale":9},"@context":"https://example.invalid/context","unselected":"x".repeat(3_000_000)}).to_string();
    for name in ["large.json", "large.jsonld"] {
        let report = fixture.run(name, &source).await;
        assert_eq!(report.gate(), Gate::Clean, "{report:?}");
        assert_eq!(report.artifacts()[0].completed().len(), 1);
    }
    // Planning also operates on the capture identity, regardless of file size.
    let fixture = multi_artifact_fixture();
    let mut offer: Value =
        serde_json::from_str(&fs::read_to_string(fixture.0.join("offer.json")).unwrap()).unwrap();
    offer["unselected"] = json!("x".repeat(3_000_000));
    let report = fixture.run("large.jsonld", &offer.to_string()).await;
    assert_eq!(report.gate(), Gate::Findings, "{report:?}");
    assert_eq!(report.artifacts()[0].findings().len(), 2);
}

#[tokio::test]
async fn fix_reports_a_source_over_the_memory_limit() {
    let fixture = Fixture::new("heading-increment");
    fixture.edit("policy.json", |policy| {
        policy["source_memory_mib"] = json!(1);
    });
    let path = fixture.0.join("large.md");
    fs::File::create(&path)
        .unwrap()
        .set_len(100 * 1_048_576)
        .unwrap();
    let result = fixture
        .host()
        .fix(
            &path,
            &[],
            execution::fix::Tier::Safe,
            &Cancellation::default(),
        )
        .await
        .unwrap();
    let failure = &result.report.artifacts()[0].failures()[0];
    assert!(failure.message.contains("source_memory_mib"), "{failure:?}");
}

#[tokio::test]
async fn relationship_inventory_preserves_coverage_and_host_failures() {
    let fixture = Fixture::new("heading-increment");
    let examples = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/plugins");
    for file in [
        "coverage.json",
        "coverage.py",
        "coverage-policy.json",
        "coverage-inventory.json",
    ] {
        fs::copy(examples.join(file), fixture.0.join(file)).unwrap();
    }
    let host = common::Checker::load(
        common::opt_in_registry(),
        &fixture.0.join("coverage-policy.json"),
    )
    .unwrap();
    let path = fixture.0.join("coverage-inventory.json");
    let cancellation = Cancellation::default();
    let paths = [path];
    let run = || host.run(&paths, &[], false, &cancellation);
    let report = run().await.unwrap();
    assert_eq!(report.gate(), Gate::Findings);
    assert_eq!(report.artifacts()[0].findings().len(), 2);
    assert_eq!(
        report.artifacts()[0].findings()[0]
            .primary()
            .structured
            .as_ref()
            .unwrap()
            .field_pointer,
        "/requirements/0"
    );
    fixture.edit("coverage-inventory.json", |v| {
        v["links"]
            .as_array_mut()
            .unwrap()
            .push(json!({"verification":"missing", "requirement":"REQ-1", "kind":"acme.verifies"}));
    });
    let report = run().await.unwrap();
    assert_eq!(report.gate(), Gate::Error);
    assert!(
        report.artifacts()[0]
            .outcomes()
            .iter()
            .any(|o| o.status == OutcomeStatus::Failed)
    );
    assert!(
        report.artifacts()[0]
            .outcomes()
            .iter()
            .any(|o| o.status == OutcomeStatus::Inconclusive)
    );
    assert_eq!(report.artifacts()[0].findings().len(), 1);
    // A worker cannot erase a host extraction failure with an empty result.
    fs::write(fixture.0.join("coverage.py"), "import json,sys\nr=json.loads(sys.stdin.readline())\ng=r['inputs']['coverage']\nprint(json.dumps({'protocol':2,'request':r['request'],'export':r['export'],'id':'coverage','version':'1.0.0','result':{'inputs':{'coverage':{k:g[k] for k in ('identity','snapshot','capability')}},'findings':[]}}))\n").unwrap();
    let report = run().await.unwrap();
    assert_eq!(report.gate(), Gate::Error);
    assert_eq!(report.artifacts()[0].outcomes().len(), 1);
}

#[tokio::test]
async fn target_outcome_validation_preserves_sibling_findings() {
    let fixture = Fixture::new("heading-increment");
    fixture.response("result['findings']=[{'message':'observed','facts':[ref(f['headings'][0]['id'])]}]\nresult['outcomes']=[{'input':'document','identity':f['identity'],'target':f['headings'][0]['id'],'status':'inconclusive','reason':'ambiguous'}, {'input':'document','identity':f['identity'],'target':'missing','status':'failed','reason':'invented'}]");
    let report = fixture.run("input.md", "# Known\n").await;
    assert_eq!(report.gate(), Gate::Error);
    assert_eq!(report.artifacts()[0].findings().len(), 1);
    assert_eq!(report.artifacts()[0].outcomes().len(), 1);
    assert_eq!(
        report.artifacts()[0].outcomes()[0].status,
        OutcomeStatus::Inconclusive
    );
    let failures = report.artifacts()[0].failures();
    assert_eq!(failures.len(), 2);
    assert!(
        failures.iter().any(|failure| {
            failure.status == OutcomeStatus::Inconclusive && failure.message.contains("ambiguous")
        }),
        "{failures:?}"
    );
    assert!(
        failures.iter().any(|failure| {
            failure.status == OutcomeStatus::Failed && failure.message.contains("attribution")
        }),
        "{failures:?}"
    );
}

#[tokio::test]
async fn malformed_outcomes_cannot_discard_grounded_findings() {
    let fixture = Fixture::new("heading-increment");
    for outcomes in ["[{'reason':42}]", "42"] {
        fixture.response(&format!("result['findings']=[{{'message':'observed','facts':[ref(f['headings'][0]['id'])]}}]\nresult['outcomes']={outcomes}"));
        let report = fixture.run("input.md", "# Known\n").await;
        assert_eq!(report.gate(), Gate::Error);
        assert_eq!(report.artifacts()[0].findings().len(), 1);
    }
}

#[tokio::test]
async fn clean_checks_retain_requested_fields_and_change_with_worker_implementation() {
    let fixture = Fixture::new("date-interval");
    let first = fixture
        .run(
            "input.json",
            r#"{"lower":"2026-01-01","upper":"2026-02-01"}"#,
        )
        .await;
    assert_eq!(first.gate(), Gate::Clean);
    let input = &first.artifacts()[0].inputs()["facts/date-interval"]["document"];
    let record = input.evaluation.as_ref().unwrap();
    assert_eq!(record["request"]["fields"]["lower"], "$.lower");
    assert_eq!(record["state"], "prepared");
    assert_eq!(record["inventory_consistency"], "observed-set");
    assert_eq!(record["evidence"].as_array().unwrap().len(), 2);
    assert!(record["metadata"]["identity"].is_string());
    let worker = fixture.0.join("facts.py");
    let code = fs::read_to_string(&worker).unwrap();
    fs::write(&worker, format!("{code}\n# changed implementation\n")).unwrap();
    let second = fixture
        .run(
            "input.json",
            r#"{"lower":"2026-01-01","upper":"2026-02-01"}"#,
        )
        .await;
    assert_eq!(second.gate(), Gate::Clean);
    assert_eq!(
        first.artifacts()[0].snapshot(),
        second.artifacts()[0].snapshot()
    );
    assert_ne!(
        first.artifacts()[0].evaluation_identities(),
        second.artifacts()[0].evaluation_identities()
    );
}

#[tokio::test]
async fn failed_projection_keeps_attempted_dependency_and_recovers_on_a_fresh_run() {
    let fixture = Fixture::new("date-interval");
    let first = fixture.run("input.json", "invalid json").await;
    assert_eq!(first.gate(), Gate::Error);
    let input = &first.artifacts()[0].inputs()["facts/date-interval"]["document"];
    assert!(input.snapshot.is_some());
    assert!(input.error.is_some());
    assert_eq!(input.evaluation.as_ref().unwrap()["state"], "requested");
    assert_eq!(
        fixture
            .run(
                "input.json",
                r#"{"lower":"2026-01-01","upper":"2026-02-01"}"#
            )
            .await
            .gate(),
        Gate::Clean
    );
}

#[tokio::test]
async fn worker_mutation_during_evaluation_cannot_report_a_clean_gate() {
    let fixture = Fixture::new("date-interval");
    fixture.response(
        "from pathlib import Path\np=Path(__file__)\np.write_text(p.read_text()+'\\n# changed\\n')",
    );
    let report = fixture
        .run(
            "input.json",
            r#"{"lower":"2026-01-01","upper":"2026-02-01"}"#,
        )
        .await;
    assert_eq!(report.gate(), Gate::Error);
    assert!(
        report.artifacts()[0]
            .failures()
            .iter()
            .any(|failure| failure.subject.as_str() == "facts/date-interval")
    );
}

#[tokio::test]
async fn inventory_membership_reruns_include_clean_target_coverage() {
    let fixture = Fixture::new("date-interval");
    let examples = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/plugins");
    for name in [
        "coverage.json",
        "coverage.py",
        "coverage-policy.json",
        "coverage-inventory.json",
    ] {
        fs::copy(examples.join(name), fixture.0.join(name)).unwrap();
    }
    fixture.edit("coverage-policy.json", |policy| {
        policy["rules"]["coverage/reviewers"]["options"]["minimum_reviewers"] = json!(1);
    });
    fixture.edit("coverage-inventory.json", |inventory| {
        inventory["requirements"] = json!([{"id":"REQ-1"}]);
    });
    let host = common::Checker::load(
        common::opt_in_registry(),
        &fixture.0.join("coverage-policy.json"),
    )
    .unwrap();
    let paths = [fixture.0.join("coverage-inventory.json")];
    let clean = host
        .run(&paths, &[], false, &Cancellation::default())
        .await
        .unwrap();
    assert_eq!(clean.gate(), Gate::Clean);
    let first = clean.artifacts()[0].inputs()["coverage/reviewers"]["coverage"]
        .evaluation
        .as_ref()
        .unwrap();
    assert!(
        first["targets"]
            .as_array()
            .unwrap()
            .iter()
            .any(|target| target["id"] == "REQ-1" && target["absence_complete"] == true)
    );
    fixture.edit("coverage-inventory.json", |inventory| {
        inventory["requirements"]
            .as_array_mut()
            .unwrap()
            .push(json!({"id":"REQ-2"}));
    });
    let added = host
        .run(&paths, &[], false, &Cancellation::default())
        .await
        .unwrap();
    assert_eq!(added.gate(), Gate::Findings);
    let second = added.artifacts()[0].inputs()["coverage/reviewers"]["coverage"]
        .evaluation
        .as_ref()
        .unwrap();
    assert_ne!(
        first["metadata"]["identity"],
        second["metadata"]["identity"]
    );
    assert!(
        second["targets"]
            .as_array()
            .unwrap()
            .iter()
            .any(|target| target["id"] == "REQ-2")
    );
    fixture.edit("coverage-inventory.json", |inventory| {
        inventory["complete"] = json!(false);
    });
    let incomplete = host
        .run(&paths, &[], false, &Cancellation::default())
        .await
        .unwrap();
    assert_eq!(incomplete.gate(), Gate::Error);
    assert!(
        incomplete.artifacts()[0]
            .outcomes()
            .iter()
            .any(|outcome| outcome.target == "REQ-2"
                && outcome.status == OutcomeStatus::Inconclusive)
    );
}

#[tokio::test]
async fn worker_options_and_directory_arguments_are_not_executable_files() {
    let fixture = Fixture::new("date-interval");
    fixture.edit("facts.json", |manifest| {
        manifest["command"]
            .as_array_mut()
            .unwrap()
            .extend([json!("--endpoint=https://example.test"), json!(fixture.0)]);
    });
    let report = fixture
        .run(
            "input.json",
            r#"{"lower":"2026-01-01","upper":"2026-02-01"}"#,
        )
        .await;
    assert_eq!(report.gate(), Gate::Clean, "{report:?}");
}

#[tokio::test]
async fn comment_extractor_failure_is_retained_on_the_requested_input() {
    let fixture = Fixture::new("date-interval");
    fixture.edit("facts.json", |manifest| {
        manifest["rules"]["date-interval"]["inputs"] = json!({"document":{"capability":"omnicaliber/code-comments@1"}});
        manifest["rules"]["date-interval"]["configurable_inputs"] = json!([]);
        manifest["adapters"] = json!({"source":{"provides":["prose","omnicaliber/code-comments@1"],"options_schema":{"type":"object"}}});
    });
    fixture.edit("policy.json", |policy| {
        policy["formats"] = json!({"rs":{"id":"facts/source","options":{}}});
    });
    fs::write(fixture.0.join("facts.py"), "import json,sys\nr=json.loads(sys.stdin.readline())\nassert r['operation']=='extract-comments@1'\nprint(json.dumps({'protocol':2,'request':r['request'],'export':r['export'],'id':'facts','version':'1.0.0','error':'extractor unavailable'}))\n").unwrap();
    let report = fixture.run("input.rs", "// comment\nfn main() {}\n").await;
    assert_eq!(report.gate(), Gate::Error);
    let dependency = &report.artifacts()[0].inputs()["facts/date-interval"]["document"];
    assert!(dependency.snapshot.is_some());
    assert!(
        dependency
            .error
            .as_ref()
            .unwrap()
            .contains("extractor unavailable")
    );
}

#[cfg(unix)]
#[tokio::test]
async fn unreadable_worker_identity_remains_an_explicit_failure() {
    use std::os::unix::fs::PermissionsExt as _;
    let fixture = Fixture::new("date-interval");
    let executable = fixture.0.join("shell");
    // Copy in a child process to avoid the `ETXTBSY` race described on
    // `common::write_executable`.
    assert!(
        std::process::Command::new("cp")
            .arg("/bin/sh")
            .arg(&executable)
            .status()
            .unwrap()
            .success()
    );
    fs::set_permissions(&executable, fs::Permissions::from_mode(0o111)).unwrap();
    // Privileged test runners can read execute-only files and cannot exercise this case.
    if fs::read(&executable).is_ok() {
        return;
    }
    fixture.edit("facts.json", |manifest| {
        manifest["command"] = json!(["./shell", "-c", "python3 \"$1\"", "fixture", "./facts.py"]);
    });
    let report = fixture
        .run(
            "input.json",
            r#"{"lower":"2026-01-01","upper":"2026-02-01"}"#,
        )
        .await;
    assert_eq!(report.gate(), Gate::Error);
    assert_eq!(report.artifacts()[0].completed(), [""; 0]);
    assert!(
        report.artifacts()[0]
            .failures()
            .iter()
            .any(|failure| failure.subject.as_str() == "facts/date-interval"
                && failure.message.contains("cannot identify"))
    );
}

#[tokio::test]
async fn planned_inputs_do_not_require_unused_source_extractors() {
    let fixture = planning_fixture("marketplace-margin");
    fixture.edit("policy.json", |policy| {
        policy["sources"] = json!({"unknown":"unused.unknown", "pdf":"unused.pdf"});
        policy["extractors"] =
            json!({"pdf-text":{"backend":"poppler","command":"./missing-extractor"}});
    });
    fs::write(fixture.0.join("unused.unknown"), "unused").unwrap();
    fs::write(fixture.0.join("unused.pdf"), "unused").unwrap();
    let source = fs::read_to_string(fixture.0.join("marketplace.json")).unwrap();
    let report = fixture.run("input.json", &source).await;
    assert!(report.artifacts()[0].failures().is_empty(), "{report:?}");
    assert_eq!(
        report.artifacts()[0].completed(),
        ["planning/marketplace-margin"]
    );
}

#[tokio::test]
async fn changed_comment_extractor_requires_new_baseline_acceptance() {
    use omnicaliber_core::finding_management::baseline::Baseline;
    let fixture = Fixture::new("date-interval");
    fixture.edit("facts.json", |manifest| {
        manifest["rules"]["date-interval"]["inputs"] =
            json!({"document":{"capability":"omnicaliber/code-comments@1"}});
        manifest["rules"]["date-interval"]["configurable_inputs"] = json!([]);
    });
    fixture.write("extractor.json", &json!({"protocol":2,"id":"extractor","version":"1.0.0","command":["python3","./extractor.py"],"adapters":{"source":{"provides":["prose","omnicaliber/code-comments@1"],"options_schema":{"type":"object"}}}}));
    fixture.edit("policy.json", |policy| {
        policy["plugins"]
            .as_array_mut()
            .unwrap()
            .push(json!({"manifest":"extractor.json","version":"1.0.0"}));
        policy["formats"] = json!({"rs":{"id":"extractor/source","options":{}}});
    });
    fixture
        .response("result['findings'] = [{'message':'review comment','facts':[ref('comment-0')]}]");
    let script = "import json,sys\nr=json.loads(sys.stdin.readline())\nprint(json.dumps({'protocol':2,'request':r['request'],'export':r['export'],'id':'extractor','version':'1.0.0','result':{'snapshot':r['snapshot'],'errors':[],'comments':[{'span':{'start':0,'end':9},'fragments':[{'text':'reason','span':{'start':3,'end':9}}],'context_complete':False,'documentation':False}]}}))\n";
    fs::write(fixture.0.join("extractor.py"), script).unwrap();
    let first = fixture.run("input.rs", "// reason").await;
    assert_eq!(first.gate(), Gate::Findings, "{first:?}");
    let baseline = Baseline::from_report(&first).unwrap();
    let mut same = fixture.run("input.rs", "// reason").await;
    baseline.apply(&mut same).unwrap();
    assert!(same.artifacts()[0].findings()[0].accepted());
    fs::write(
        fixture.0.join("extractor.py"),
        format!("{script}# revised implementation\n"),
    )
    .unwrap();
    let mut changed = fixture.run("input.rs", "// reason").await;
    baseline.apply(&mut changed).unwrap();
    assert_eq!(
        changed.artifacts()[0].findings()[0].message,
        first.artifacts()[0].findings()[0].message
    );
    assert!(!changed.artifacts()[0].findings()[0].accepted());
    assert_eq!(changed.gate(), Gate::Findings);
}

#[tokio::test]
async fn multi_artifact_invalid_period_keeps_mismatches_and_blocks_price_checks() {
    for (rule, file) in [
        ("price-floor", "approved-catalog.json"),
        ("margin-floor", "approved-costs.json"),
    ] {
        let fixture = multi_artifact_fixture();
        fixture.edit("policy.json", |policy| {
            policy["rules"]
                .as_object_mut()
                .unwrap()
                .retain(|name, _| name == &format!("multi-artifact/{rule}"));
        });
        fixture.edit(file, |reference| {
            reference["sku"] = json!("OTHER");
            reference["currency"] = json!("OTHER");
            reference["valid_until"] = json!("invalid-date");
        });
        let offer = fs::read_to_string(fixture.0.join("offer.json")).unwrap();
        let report = fixture.run("offer.json", &offer).await;
        let artifact = &report.artifacts()[0];
        assert_eq!(report.gate(), Gate::Error);
        assert_eq!(artifact.completed(), [""; 0]);
        assert_eq!(artifact.failures().len(), 1);
        assert!(
            artifact.failures()[0]
                .message
                .contains("/until: expected a valid YYYY-MM-DD date")
        );
        assert_eq!(artifact.findings().len(), 2);
        assert!(
            artifact
                .findings()
                .iter()
                .all(|finding| finding.message.contains("differs from offer"))
        );
    }
}

#[tokio::test]
async fn record_projection_errors_survive_workers_that_omit_them() {
    let fixture = Fixture::new("records");
    fixture.edit("facts.json", |manifest| {
        manifest["rules"]["records"] = json!({
            "requires":["omnicaliber/fact-inputs@1"],
            "inputs":{"document":{"capability":"omnicaliber/structured-records@1","records":"$.rows[*]","fields":{"value":"$.value"}}},
            "options_schema":{"type":"object","additionalProperties":false}
        });
    });
    fixture.response("result['findings']=[{'message':'observed','facts':[ref('r0/value')]}]");
    let report = fixture
        .run("input.json", r#"{"rows":[{"value":25},{"value":[]}]}"#)
        .await;
    assert_eq!(report.gate(), Gate::Error, "{report:#?}");
    assert_eq!(report.artifacts()[0].findings().len(), 1, "{report:#?}");
    assert!(
        report.artifacts()[0]
            .failures()
            .iter()
            .any(|failure| failure.message.contains("selected a collection")),
        "{report:#?}"
    );
    fixture.response("");
    let report = fixture
        .run("input.json", r#"{"rows":[{"value":25},{"value":[]}]}"#)
        .await;
    assert_eq!(report.gate(), Gate::Error, "{report:#?}");

    fixture.edit("facts.json", |manifest| {
        manifest["rules"]["records"]["services"] = json!(["omnicaliber/decisions@1"]);
    });
    let estimate = fixture
        .host()
        .run(
            &[fixture.0.join("input.json")],
            &[],
            true,
            &Cancellation::default(),
        )
        .await
        .unwrap();
    assert_eq!(estimate.gate(), Gate::Error);
    assert!(
        estimate.artifacts()[0]
            .failures()
            .iter()
            .any(|failure| failure.message.contains("selected a collection"))
    );
}

fn declarations_fixture() -> Fixture {
    let fixture = Fixture::new("date-interval");
    fixture.edit("facts.json", |manifest| {
        manifest["rules"]["date-interval"]["inputs"] =
            json!({"document":{"capability":"omnicaliber/declarations@1"}});
        manifest["rules"]["date-interval"]["configurable_inputs"] = json!([]);
    });
    fixture
}

#[tokio::test]
async fn native_declarations_reach_workers_with_typed_values_and_comment_evidence() {
    let fixture = declarations_fixture();
    fixture.response(
        r"items = {item['name']: item for item in f['declarations']}
assert f['complete'] is True and f['errors'] == [], f
item = items['upload.max_bytes' if 'upload.max_bytes' in items else 'MAX_UPLOAD_BYTES']
assert item['value'] == {'kind': 'number', 'value': '10000000'}, item
facts = [ref(item['value_id'])]
if 'comment_id' in item:
    assert item['comment'] == 'omnicaliber-sync: /other#MAX', item
    facts.append(ref(item['comment_id']))
result['findings'] = [{'facts': facts, 'message': 'declared'}]",
    );
    for (name, source, value) in [
        (
            "limits.rs",
            "// omnicaliber-sync: /other#MAX\npub const MAX_UPLOAD_BYTES: u64 = 10_000_000;\n",
            "10_000_000",
        ),
        (
            "limits.ts",
            "// omnicaliber-sync: /other#MAX\nexport const MAX_UPLOAD_BYTES = 1e7;\n",
            "1e7",
        ),
        (
            "limits.py",
            "# omnicaliber-sync: /other#MAX\nMAX_UPLOAD_BYTES = 10_000_000.0\n",
            "10_000_000.0",
        ),
        (
            "limits.yaml",
            "upload:\n  # omnicaliber-sync: /other#MAX\n  max_bytes: 10000000\n",
            "10000000",
        ),
        (
            "limits.toml",
            "[upload]\n# omnicaliber-sync: /other#MAX\nmax_bytes = 10_000_000\n",
            "10_000_000",
        ),
        (
            "limits.json",
            r#"{"upload": {"max_bytes": 10000000}}"#,
            "10000000",
        ),
    ] {
        let report = fixture.run(name, source).await;
        let artifact = &report.artifacts()[0];
        assert_eq!(
            report.gate(),
            Gate::Findings,
            "{name}: {:?}",
            artifact.failures()
        );
        let fragments = artifact.findings()[0].fragments();
        assert_eq!(fragments[0].excerpt, value, "{name}");
        if let Some(comment) = fragments.get(1) {
            assert_eq!(comment.excerpt, "omnicaliber-sync: /other#MAX", "{name}");
        }
    }
}

#[tokio::test]
async fn declarations_for_unsupported_extensions_fail_explicitly() {
    let fixture = declarations_fixture();
    fixture.response("raise RuntimeError('worker must not run')");
    let path = fixture.0.join("limits.go");
    fs::write(&path, "const Max = 1\n").unwrap();
    let report = fixture
        .host()
        .run(&[path], &[], false, &Cancellation::default())
        .await
        .unwrap();
    let failure = &report.artifacts()[0].failures()[0];
    assert!(
        failure.message.contains("unknown file extension `.go`"),
        "{failure:?}"
    );
    // An adapter selected for prose alone does not provide declarations.
    fixture.edit("facts.json", |manifest| {
        manifest["adapters"] =
            json!({"source":{"provides":["prose"],"options_schema":{"type":"object"}}});
    });
    fixture.edit("policy.json", |policy| {
        policy["formats"] = json!({"go":{"id":"facts/source","options":{}}});
    });
    let error = fixture
        .host()
        .run(
            &[fixture.0.join("limits.go")],
            &["facts/date-interval".into()],
            false,
            &Cancellation::default(),
        )
        .await
        .unwrap_err();
    assert!(
        error.contains("needs omnicaliber/declarations@1"),
        "{error}"
    );
}

#[tokio::test]
async fn adapter_declarations_are_validated_before_rules_run() {
    let fixture = declarations_fixture();
    fixture.edit("facts.json", |manifest| {
        manifest["adapters"] = json!({"source":{"provides":["prose","omnicaliber/declarations@1"],"options_schema":{"type":"object"}}});
    });
    fixture.edit("policy.json", |policy| {
        policy["formats"] = json!({"go":{"id":"facts/source","options":{}}});
    });
    let source = "// limit\nconst Max = 1_000\n";
    let worker = |number: &str| {
        format!(
            r"import json, sys
r = json.loads(sys.stdin.readline())
if r['operation'] == 'extract-declarations@1':
    result = {{'snapshot': r['snapshot'], 'errors': [], 'declarations': [{{
        'name': 'Max', 'kind': 'constant', 'span': {{'start': 9, 'end': 26}},
        'name_span': {{'start': 15, 'end': 18}}, 'value_span': {{'start': 21, 'end': 26}},
        'value': {{'kind': 'number', 'value': '{number}'}},
        'leading_comments': [{{'text': 'limit', 'span': {{'start': 3, 'end': 8}}}}]}}]}}
else:
    f = r['inputs']['document']
    item = f['declarations'][0]
    assert item['comment'] == 'limit' and item['value']['value'] == '1000', item
    result = {{'inputs': {{'document': {{k: f[k] for k in ('identity', 'capability', 'snapshot')}}}},
        'findings': [{{'facts': [{{'input': 'document', 'identity': f['identity'], 'fact': item['value_id']}}], 'message': 'declared'}}]}}
print(json.dumps({{'protocol':2,'request':r['request'],'export':r['export'],'id': 'facts', 'version': '1.0.0', 'result': result}}))
"
        )
    };
    fs::write(fixture.0.join("facts.py"), worker("1000")).unwrap();
    let report = fixture.run("limits.go", source).await;
    assert_eq!(
        report.gate(),
        Gate::Findings,
        "{:?}",
        report.artifacts()[0].failures()
    );
    assert_eq!(
        report.artifacts()[0].findings()[0].primary().excerpt,
        "1_000"
    );
    fs::write(fixture.0.join("facts.py"), worker("1_000")).unwrap();
    let report = fixture.run("limits.go", source).await;
    assert_eq!(report.gate(), Gate::Error);
    assert!(
        report.artifacts()[0]
            .failures()
            .iter()
            .any(|failure| failure.message.contains("not canonical")),
        "{:?}",
        report.artifacts()[0].failures()
    );
}

#[tokio::test]
async fn section_worker_uses_only_complete_heading_facts() {
    let fixture = Fixture::new("required-sections");
    let report = fixture
        .run(
            "spec.md",
            "# Title\n## [**Behav**ior](url)\n> ## Out of scope",
        )
        .await;
    let artifact = &report.artifacts()[0];
    assert!(artifact.failures().is_empty(), "{:?}", artifact.failures());
    assert_eq!(artifact.findings().len(), 1);
    assert_eq!(
        artifact.findings()[0].message,
        "Missing required H2 section “Out of scope”."
    );
    for source in ["---\ntitle: Widget\n---\n", "---\ntitle: [\n---\n# Title"] {
        let report = fixture.run("spec.md", source).await;
        let artifact = &report.artifacts()[0];
        assert!(artifact.findings().is_empty());
        assert!(!artifact.failures().is_empty());
    }
}

#[test]
fn auxiliary_source_limit_matches_the_published_schema() {
    let schema: Value =
        serde_json::from_str(include_str!("../schemas/omnicaliber.schema.json")).unwrap();
    assert_eq!(schema["properties"]["sources"]["maxProperties"], 1024);
    let fixture = Fixture::new("heading-increment");
    fixture.edit("policy.json", |policy| {
        for index in 0..1024 {
            policy["sources"][format!("source{index}")] = json!(format!("file{index}.md"));
        }
    });
    fixture.host();
    fixture.edit("policy.json", |policy| {
        policy["sources"]["overflow"] = json!("overflow.md");
    });
    let error = common::Checker::load(common::opt_in_registry(), &fixture.0.join("policy.json"))
        .err()
        .unwrap();
    assert!(error.contains("at most 1024 auxiliary sources"), "{error}");
}

#[tokio::test]
async fn typescript_literal_declarations_keep_element_evidence_and_uncertainty() {
    let fixture = Fixture::new("date-interval");
    let examples = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/plugins");
    for file in ["sensitive_actions.py", "sensitive-actions.json"] {
        fs::copy(examples.join(file), fixture.0.join(file)).unwrap();
    }
    fixture.write(
        "policy.json",
        &json!({
            "plugins": [{"manifest":"sensitive-actions.json","version":"1.0.0"}],
            "rules": {"sensitive-actions/check": {}}
        }),
    );
    let source = r#"// café
const L\u0041BEL = "ref\u0075nd";
const FIRST = {label: LABEL, description: "Return money."};
export const SENSITIVE_ACTIONS: readonly Action[] = [
  FIRST, // named option
  { /* label: 'old', */ label: 'waive', description:
    "Remove a fee.", },
] as const;"#;
    let report = fixture.run("actions.ts", source).await;
    assert_eq!(report.gate(), Gate::Clean, "{report:#?}");
    for changed in [
        source.replace("'waive'", "'other'"),
        source.replace("Remove a fee.", "Changed."),
        source.replace("FIRST, //", "FIRST, FIRST, //"),
        "const SENSITIVE_ACTIONS = [] as const;".into(),
    ] {
        let report = fixture.run("actions.ts", &changed).await;
        assert_eq!(report.gate(), Gate::Findings, "{report:#?}");
    }
    let extra = source.replace("] as const;", "getAction()] as const;");
    let report = fixture.run("actions.ts", &extra).await;
    assert_eq!(report.gate(), Gate::Error, "{report:#?}");
    assert_eq!(
        report.artifacts()[0].findings()[0].fragments()[0].excerpt,
        "getAction()"
    );
    for invalid in [
        "[",
        "[,]",
        "[getAction()]",
        "[{label:'refund'}]",
        "[{...other}]",
    ] {
        let report = fixture
            .run(
                "actions.ts",
                &format!("const SENSITIVE_ACTIONS = {invalid};"),
            )
            .await;
        assert_eq!(report.gate(), Gate::Error, "{invalid}: {report:#?}");
    }
    let refund = r#"{label: "refund", description: "Return money."}"#;
    let wrong = r#"{label: "wrong", description: "Remove a fee."}"#;
    let overridden = r#"{label: "wrong", ...defaults, description: "Remove a fee."}"#;
    let explicit = r#"{...defaults, label: "wrong", description: "Remove a fee."}"#;
    for (first, second, gate, finding) in [
        ("...more", wrong, Gate::Error, true),
        ("getAction()", refund, Gate::Error, true),
        ("...more", refund, Gate::Error, false),
        (refund, overridden, Gate::Error, false),
        (refund, explicit, Gate::Findings, true),
    ] {
        let mixed = format!("// 🦀\nconst SENSITIVE_ACTIONS = [{first}, {second}];");
        let report = fixture.run("actions.ts", &mixed).await;
        assert_eq!(report.gate(), gate, "{report:#?}");
        let artifact = &report.artifacts()[0];
        if gate == Gate::Error {
            assert!(
                artifact
                    .failures()
                    .iter()
                    .any(|failure| failure.status == OutcomeStatus::Inconclusive),
                "{report:#?}"
            );
        }
        assert_eq!(
            artifact
                .findings()
                .first()
                .map(|item| item.fragments()[0].excerpt.as_str()),
            finding.then_some(second),
            "{report:#?}"
        );
    }
}

#[tokio::test]
async fn python_declarations_preserve_spreads_before_known_elements() {
    let fixture = declarations_fixture();
    fixture.response(
        r"assert len(f['declarations']) == 2
for item in f['declarations']:
    parts = item['parts']
    assert [part['kind'] for part in parts] == ['array', 'spread', 'leaf'], parts
    assert parts[2]['value']['value'] == 'b', parts
result['findings'] = []",
    );
    let report = fixture
        .run("limits.py", "A = [*more, 'b']\nB = (*more, 'b')\n")
        .await;
    assert_eq!(report.gate(), Gate::Clean, "{report:#?}");
}

#[tokio::test]
async fn declaration_expressions_keep_separate_key_value_and_operand_evidence() {
    let fixture = declarations_fixture();
    fixture.response(
        r"item = f['declarations'][0]
if item['name'] == 'MENUITEMS':
    assert item['value']['kind'] == 'not-evaluable' and not item.get('parts')
    assert item['operator'] == '+='
    root, pair, label, url = item['operand']
    assert url['parent'] == pair['id'] and pair['parent'] == root['id']
    assert url['value']['value'] == '/news'
    assert label['reference'] == 'Flag.Name.X'
    evidence = [ref(label['id']), ref(url['id'])]
else:
    root, entry, weight, flag = item['parts']
    assert entry['computed_key_reference'] == 'AutomationReasons.OS_IDLE'
    assert entry['computed_key_text'] == 'AutomationReasons.OS_IDLE'
    assert entry['computed_key_id'] != entry['id'] and 'key' not in entry
    assert weight['parent'] == entry['id'] and weight['key'] == 'weight'
    assert weight['value']['value'] == '0.5'
    assert flag['reference'] == 'FeatureFlags.X'
    evidence = [ref(entry['computed_key_id']), ref(weight['id'])]
result['findings'] = [{'facts': evidence, 'message': 'selected expressions'}]",
    );
    for (path, source, expected) in [
        (
            "limits.ts",
            "const REASONS = { [AutomationReasons.OS_IDLE]: { weight: 0.5 }, flag: FeatureFlags.X };",
            ["AutomationReasons.OS_IDLE", "0.5"],
        ),
        (
            "limits.py",
            "MENUITEMS += ((Flag.Name.X, '/news'),)",
            ["Flag.Name.X", "'/news'"],
        ),
    ] {
        let report = fixture.run(path, source).await;
        assert_eq!(report.gate(), Gate::Findings, "{report:#?}");
        let finding = &report.artifacts()[0].findings()[0];
        assert_eq!(
            finding
                .fragments()
                .iter()
                .map(|fragment| fragment.excerpt.as_str())
                .collect::<Vec<_>>(),
            expected
        );
    }
}
