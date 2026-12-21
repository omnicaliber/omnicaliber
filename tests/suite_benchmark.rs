//! Compare small rule cases with and without interpreter startup.
#![allow(clippy::unwrap_used, reason = "benchmark fixtures")]
mod common;
use omnicaliber_core::{
    execution::harness::Suite,
    plugins::{Cancellation, Host},
};
use serde_json::json;
use std::{
    fs,
    path::Path,
    time::{Duration, Instant},
};

#[tokio::test]
#[ignore = "manual timing experiment"]
async fn small_cases() {
    let registry = common::registry();
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let config = root.join("policy.json");
    let suite = root.join("suite.json");
    let log = root.join("times");
    let sdk = Path::new(env!("CARGO_MANIFEST_DIR")).join("python");
    fs::write(
        root.join("worker.py"),
        format!(
            r#"
import sys, time
sys.path.insert(0, {sdk:?})
from omnicaliber_worker import Worker, DocumentRule
log = open({log:?}, 'a')
def check(document, options):
    start = time.process_time_ns()
    matches = list(document.source.split("absent"))
    print("check", time.process_time_ns() - start, file=log)
    return []
worker = Worker("bench", "1.0.0", {{"check": DocumentRule(check)}})
print("start", time.process_time_ns(), file=log)
worker.serve()
"#
        ),
    )
    .unwrap();
    fs::write(
        root.join("plugin.json"),
        json!({
            "protocol":2, "id":"bench", "version":"1.0.0", "command":["python3","./worker.py"],
            "rules":{"check":{"requires":["source"],"options_schema":{"type":"object"}}}
        })
        .to_string(),
    )
    .unwrap();
    for worker in [false, true] {
        let rule = if worker {
            "bench/check"
        } else {
            "omnicaliber/no-em-dash"
        };
        let mut policy = json!({"rules":{(rule):{}}});
        if worker {
            policy["plugins"] = json!([{"manifest":"plugin.json","version":"1.0.0"}]);
        }
        fs::write(&config, policy.to_string()).unwrap();
        let cases: Vec<_> = (0..100).map(|n| json!({
            "name":n.to_string(),"rule":rule,"path":"same.md","text":format!("Small case {n}.")
        })).collect();
        let mut data = json!({"config":"policy.json","cases":cases});
        if worker && std::env::var_os("BENCH_REUSE").is_some() {
            data["reuse_workers"] = json!(["bench"]);
        }
        fs::write(&suite, data.to_string()).unwrap();
        let suite = Suite::load(&suite).unwrap();
        for trial in 0..4 {
            fs::write(&log, "").unwrap();
            let start = Instant::now();
            for _ in 0..100 {
                Host::load(registry, &config).unwrap();
            }
            let load = start.elapsed() / 100;
            let start = Instant::now();
            let outcome = tokio::time::timeout(
                Duration::from_secs(90),
                suite.run(registry, None, &Cancellation::default()),
            )
            .await
            .unwrap()
            .unwrap();
            let wall = start.elapsed();
            assert!(outcome.passed(), "{:?}", outcome.cases[0]);
            let times = fs::read_to_string(&log).unwrap();
            let mut starts = 0;
            let mut checks = 0;
            let mut startup = Duration::ZERO;
            let mut evaluation = Duration::ZERO;
            for line in times.lines() {
                let (kind, ns) = line.split_once(' ').unwrap();
                let elapsed = Duration::from_nanos(ns.parse().unwrap());
                if kind == "start" {
                    starts += 1;
                    startup += elapsed;
                } else {
                    checks += 1;
                    evaluation += elapsed;
                }
            }
            assert_eq!(checks, if worker { 100 } else { 0 });
            eprintln!(
                "{rule} {trial}: {wall:?} load={load:?} launches={starts} startup={startup:?} evaluation={evaluation:?}"
            );
        }
    }
}
