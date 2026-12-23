//! Review a policy asset from a file or a GitHub release.
use super::{Mapping, Snapshot};
use anyhow::{Context, Result, ensure};
use serde::Deserialize;
use serde_json::{Value, json};

const ASSET: &str = "omnicaliber.pack.json";

fn segment(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 128
        && value != "."
        && value != ".."
        && value
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c))
}

fn repository(url: &str) -> Result<&str> {
    let repo = url
        .strip_prefix("https://github.com/")
        .context("expected adr@1, a local .json file or https://github.com/OWNER/REPO")?;
    ensure!(
        repo.split('/').count() == 2 && repo.split('/').all(segment),
        "invalid GitHub repository"
    );
    Ok(repo)
}

enum Source<'a> {
    File(&'a std::path::Path),
    Release { repo: &'a str, endpoint: String },
}

fn source(mapping: &Mapping, init: bool) -> Result<Source<'_>> {
    ensure!(
        mapping.records.is_none() && mapping.sections.is_empty(),
        "--records and --section apply only to bundled adr@1"
    );
    let file = std::path::Path::new(&mapping.id);
    let source = if !mapping.id.contains("://")
        && file
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("json"))
    {
        ensure!(mapping.tag.is_none(), "--tag requires a GitHub URL");
        Source::File(file)
    } else {
        let repo = repository(&mapping.id)?;
        let endpoint = if let Some(tag) = &mapping.tag {
            ensure!(segment(tag), "invalid release tag");
            format!("tags/{tag}")
        } else {
            "latest".to_owned()
        };
        Source::Release { repo, endpoint }
    };
    ensure!(
        !init || mapping.approve.is_some(),
        "pack init for local JSON and GitHub requires --approve SHA256. Run pack inspect and review the policy and source.sha256 first"
    );
    Ok(source)
}

pub(super) async fn resolve(mapping: &Mapping, init: bool) -> Result<Snapshot> {
    let (repo, endpoint) = match source(mapping, init)? {
        Source::File(file) => {
            let bytes = crate::sandbox::read(file, 1 << 20)?;
            return review(mapping, json!({"file":mapping.id}), &bytes);
        }
        Source::Release { repo, endpoint } => (repo, endpoint),
    };
    let metadata =
        crate::sandbox::download(&format!("{repo}/releases/{endpoint}"), 2 << 20, false).await?;
    let (tag, asset) = crate::sandbox::policy_asset(&metadata, mapping.tag.as_deref(), ASSET)?;
    let bytes =
        crate::sandbox::download(&format!("{repo}/releases/assets/{asset}"), 1 << 20, true).await?;
    review(
        mapping,
        json!({"repository":mapping.id,"tag":tag,"asset":ASSET,"asset_id":asset}),
        &bytes,
    )
}

fn review(mapping: &Mapping, mut source: Value, bytes: &[u8]) -> Result<Snapshot> {
    let digest = crate::sandbox::digest(bytes);
    ensure!(
        mapping.approve.as_ref().is_none_or(|pin| *pin == digest),
        "pack digest differs from --approve. Run pack inspect and review the changed policy"
    );
    let mut snapshot = decode(bytes)?;
    source["sha256"] = Value::String(digest);
    snapshot.source = source;
    Ok(snapshot)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Layer {
    id: String,
    engine: String,
    author: String,
    source: String,
    description: String,
    rules: serde_json::Map<String, Value>,
    #[serde(default)]
    overrides: Vec<Scope>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Scope {
    files: Vec<String>,
    #[serde(default)]
    exclude: Vec<String>,
    rules: serde_json::Map<String, Value>,
}

fn settings(rules: &serde_json::Map<String, Value>) -> Result<()> {
    for (id, options) in rules {
        ensure!(
            matches!(
                id.as_str(),
                "omnicaliber/heading-increment"
                    | "omnicaliber/no-em-dash"
                    | "omnicaliber/em-dash-frequency"
                    | "omnicaliber/required-sections"
            ),
            "unsupported pack rule"
        );
        ensure!(
            options.as_object().is_some_and(|fields| fields
                .keys()
                .all(|k| matches!(k.as_str(), "severity" | "enabled" | "options"))),
            "unsupported rule settings"
        );
    }
    Ok(())
}

fn decode(bytes: &[u8]) -> Result<Snapshot> {
    let [source]: [Value; 1] =
        serde_json::from_value(omnicaliber_core::config::parse_unique_json(bytes)?)?;
    let layer: Layer = serde_json::from_value(source.clone())?;
    ensure!(
        layer.engine == env!("CARGO_PKG_VERSION"),
        "incompatible pack engine"
    );
    ensure!(
        layer
            .id
            .split_once('@')
            .is_some_and(|(name, v)| segment(name)
                && !v.starts_with('0')
                && v.parse::<u64>().is_ok_and(|n| n > 0))
            && [&layer.author, &layer.description, &layer.source]
                .iter()
                .all(|s| !s.trim().is_empty()),
        "invalid pack attribution or ID"
    );
    // Reconstruct project access locally. A release cannot choose an inventory root.
    if layer
        .rules
        .contains_key("omnicaliber/link-text-matches-destination")
    {
        let pattern = source
            .pointer("/overrides/0/files/0")
            .and_then(Value::as_str)
            .context("missing decision mapping")?;
        let (dir, _) = pattern
            .rsplit_once('/')
            .context("invalid decision mapping")?;
        let sections: Vec<String> = serde_json::from_value(
            source["overrides"][0]["rules"]["omnicaliber/required-sections"]["options"]["names"]
                .clone(),
        )?;
        let mut snapshot = super::decisions(dir, &sections).map_err(anyhow::Error::msg)?;
        ensure!(
            snapshot.config["rules"] == source["rules"]
                && snapshot.config["overrides"] == source["overrides"],
            "unsupported decision policy. Publish the layers from pack inspect"
        );
        snapshot.layer = source;
        return Ok(snapshot);
    }
    ensure!(
        !layer.rules.is_empty() || layer.overrides.iter().any(|scope| !scope.rules.is_empty()),
        "empty policy"
    );
    settings(&layer.rules)?;
    for scope in &layer.overrides {
        ensure!(
            !scope.files.is_empty()
                && scope
                    .files
                    .iter()
                    .chain(&scope.exclude)
                    .all(|s| !s.is_empty()),
            "empty override pattern"
        );
        settings(&scope.rules)?;
        for (id, patch) in &scope.rules {
            ensure!(
                layer.rules.contains_key(id) || patch["enabled"].is_boolean(),
                "set enabled explicitly for rules introduced by an override"
            );
        }
    }
    let mut rules = Value::Object(layer.rules);
    super::disable_defaults(&mut rules).map_err(anyhow::Error::msg)?;
    let mut config = json!({"rules":rules});
    if !layer.overrides.is_empty() {
        config["overrides"] = source["overrides"].clone();
    }
    Ok(Snapshot {
        config,
        layer: source,
        project: Value::Null,
        source: Value::Null,
        files: vec!["**/*.md".to_owned()],
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn review_pins_exact_asset_and_rejects_commands() -> Result<()> {
        let mut mapping = Mapping {
            id: "https://github.com/team/guide".into(),
            tag: None,
            approve: None,
            sections: vec![],
            records: None,
        };
        assert_eq!(repository(&mapping.id)?, "team/guide");
        for bad in [
            "https://github.com/a/../b",
            "https://github.com/a/b?ref=c",
            "https://github.com/a/%2f",
            "https://github.com.evil/a/b",
        ] {
            assert!(repository(bad).is_err());
        }
        let mut layer = super::super::description();
        layer["rules"] = json!({"omnicaliber/heading-increment":{"severity":"error"}});
        let bytes = serde_json::to_vec(&[&layer])?;
        let preview = review(&mapping, json!({"tag":"v1"}), &bytes)?;
        assert_eq!(
            preview.config["rules"]["omnicaliber/front-matter-truncated-value"]["enabled"],
            false
        );
        assert!(
            preview.config["rules"]
                .get("omnicaliber/no-em-dash")
                .is_none()
        );
        layer["rules"] = json!({"omnicaliber/no-em-dash": {"enabled": true}});
        let opted_in = review(
            &mapping,
            json!({"tag":"v1"}),
            &serde_json::to_vec(&[&layer])?,
        )?;
        assert_eq!(
            opted_in.config["rules"]["omnicaliber/no-em-dash"]["enabled"],
            true
        );
        mapping.tag = Some("v1".into());
        assert!(source(&mapping, true).is_err());
        assert!(
            matches!(source(&mapping, false)?, Source::Release { endpoint, .. } if endpoint == "tags/v1")
        );
        mapping.approve = Some(crate::sandbox::digest(&bytes));
        for init in [false, true] {
            assert!(matches!(source(&mapping, init)?, Source::Release { .. }));
        }
        review(&mapping, json!({"tag":"v1"}), &bytes)?;
        assert!(
            review(
                &mapping,
                json!({"tag":"v1"}),
                &[bytes.as_slice(), b" "].concat()
            )
            .is_err()
        );
        for field in ["plugins", "component", "project", "extends"] {
            let mut unsafe_layer = layer.clone();
            unsafe_layer[field] = json!([]);
            assert!(decode(&serde_json::to_vec(&[unsafe_layer])?).is_err());
        }
        layer["rules"] = json!({"omnicaliber/fact-check":{}});
        assert!(decode(&serde_json::to_vec(&[layer])?).is_err());
        Ok(())
    }

    #[test]
    fn reject_ambiguous_or_empty_policies() -> Result<()> {
        let mut layer = super::super::description();
        layer["rules"] = json!({});
        assert!(decode(&serde_json::to_vec(&[&layer])?).is_err());
        layer["overrides"] =
            json!([{"files":["docs/**"],"rules":{"omnicaliber/no-em-dash":{"severity":"error"}}}]);
        assert!(decode(&serde_json::to_vec(&[&layer])?).is_err());
        layer["overrides"][0]["rules"]["omnicaliber/no-em-dash"]["enabled"] = json!(true);
        let bytes = serde_json::to_string(&[&layer])?;
        decode(bytes.as_bytes())?;
        for repeated in [
            r#""enabled":false,"enabled":true"#,
            r#""options":{"a":1,"a":2}"#,
        ] {
            let invalid = bytes.replace(r#""enabled":true"#, repeated);
            assert!(
                decode(invalid.as_bytes())
                    .err()
                    .is_some_and(|e| e.to_string().contains("duplicate object key"))
            );
        }
        Ok(())
    }

    #[test]
    fn published_decisions_round_trip() -> Result<()> {
        let pack =
            super::super::decisions("doc/adr", &["Outcome".into()]).map_err(anyhow::Error::msg)?;
        let restored = decode(&serde_json::to_vec(&[pack.layer])?)?;
        assert_eq!(pack.config, restored.config);
        assert_eq!(pack.project, restored.project);
        assert_eq!(pack.files, restored.files);
        Ok(())
    }

    #[test]
    fn require_one_uploaded_policy_on_a_published_release() -> Result<()> {
        let asset =
            json!({"name":ASSET,"id":8,"state":"uploaded","updated_at":"2026-12-01T00:00:00Z"});
        let mut release = json!({"tag_name":"v1","id":7,"draft":false,"prerelease":false,"published_at":"2026-12-01T00:00:00Z","assets":[asset]});
        let select = |release: &Value, tag| {
            crate::sandbox::policy_asset(release.to_string().as_bytes(), tag, ASSET)
        };
        assert_eq!(select(&release, None)?, ("v1".into(), 8));
        assert!(select(&release, Some("v2")).is_err());
        release["prerelease"] = json!(true);
        assert!(select(&release, None).is_err());
        assert!(select(&release, Some("v1")).is_ok());
        release["assets"] = json!([asset, asset]);
        assert!(select(&release, Some("v1")).is_err());
        Ok(())
    }
}
