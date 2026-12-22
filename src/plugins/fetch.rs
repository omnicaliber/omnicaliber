//! One explicitly selected source export. Loading a policy never retrieves data.
use super::{Cancellation, Host, local_name, protocol, requests};
use std::collections::BTreeSet;

impl Host {
    /// Ask one pinned command worker to read a single resource.
    ///
    /// # Errors
    /// Rejects unknown exports, unsupported URLs, failed exchanges and malformed
    /// results. A valid partial observation retains its artifacts and errors.
    pub async fn fetch(
        &self,
        id: &str,
        url: &str,
        cancellation: &Cancellation,
    ) -> Result<protocol::Fetched, String> {
        let worker = self.plugins.fetcher(id)?;
        let target = resource_url(url)?;
        let result = self
            .call(
                worker,
                protocol::FetchRequest {
                    operation: protocol::FetchRequestOperation::Fetch,
                    protocol: worker.manifest.protocol.into(),
                    request: requests::UNNUMBERED,
                    export: local_name(id)?.into(),
                    options: protocol::RecordUnknown(serde_json::Map::new()),
                    url: target,
                },
                cancellation,
                None,
            )
            .await?;
        check_shape(&result, id)?;
        let fetched: protocol::Fetched =
            serde_json::from_value(result).map_err(|_| format!("{id}: invalid fetch result"))?;
        validate(&fetched)?;
        Ok(fetched)
    }

    /// Ask an opted-in fetcher for one bounded inventory.
    ///
    /// # Errors
    /// Reject invalid envelopes and unauthorized exports. Bad entries leave
    /// discovery incomplete while independent entries remain available.
    pub async fn enumerate(
        &self,
        id: &str,
        url: &str,
        cancellation: &Cancellation,
    ) -> Result<protocol::Enumerated, String> {
        let worker = self.plugins.fetcher(id)?;
        let export = local_name(id)?.to_owned();
        if !worker.manifest.enumerators.contains(&export) {
            return Err(format!("{id}: fetcher does not support enumeration"));
        }
        let result = self
            .call(
                worker,
                protocol::EnumerateRequest {
                    operation: protocol::EnumerateRequestOperation::Enumerate,
                    protocol: worker.manifest.protocol.into(),
                    request: requests::UNNUMBERED,
                    export,
                    options: protocol::RecordUnknown(serde_json::Map::new()),
                    url: resource_url(url)?,
                },
                cancellation,
                None,
            )
            .await?;
        inventory(result)
    }
}

fn resource_url(url: &str) -> Result<String, String> {
    let target = reqwest::Url::parse(url).map_err(|_| "invalid resource URL")?;
    if url.len() > 8192 || target.as_str().len() > 8192 {
        return Err("resource URL exceeds 8192 bytes".into());
    }
    if url.chars().any(char::is_control)
        || !matches!(target.scheme(), "http" | "https")
        || !target.username().is_empty()
        || target.password().is_some()
        || target.query().is_some()
        || target.fragment().is_some()
    {
        return Err("expected an HTTP(S) URL without credentials, query or fragment".into());
    }
    Ok(target.into())
}

fn check_shape(result: &serde_json::Value, id: &str) -> Result<(), String> {
    // Serde also accepts positional arrays for structs and maps for unit variants.
    let Some(artifacts) = result["artifacts"].as_array() else {
        return Err(format!(
            "{id}: expected a fetch result with an artifacts array"
        ));
    };
    if artifacts.iter().any(|item| !item["format"].is_string()) {
        return Err(format!(
            "{id}: expected artifact objects with string formats"
        ));
    }
    Ok(())
}

fn label(value: &str) -> bool {
    !value.trim().is_empty() && value.len() <= 1024 && !value.chars().any(char::is_control)
}

fn listed(raw: serde_json::Value) -> Result<protocol::ListedResource, String> {
    if !raw.is_object() {
        return Err("expected an object".into());
    }
    if let Some(evidence) = raw.get("evidence") {
        check_shape(evidence, "evidence")?;
    }
    let mut item: protocol::ListedResource =
        serde_json::from_value(raw).map_err(|_| "invalid listing")?;
    item.url = resource_url(&item.url)?;
    if !label(&item.id) || !label(&item.revision) {
        return Err("invalid identity or revision".into());
    }
    if let Some(evidence) = &item.evidence {
        if item.id != evidence.id {
            return Err("mismatched evidence identity".into());
        }
        validate(evidence)?;
    }
    Ok(item)
}

fn inventory(mut raw: serde_json::Value) -> Result<protocol::Enumerated, String> {
    let items = std::mem::take(
        raw.get_mut("items")
            .and_then(serde_json::Value::as_array_mut)
            .ok_or("expected an items array")?,
    );
    let mut result: protocol::Enumerated =
        serde_json::from_value(raw).map_err(|_| "invalid enumeration result")?;
    if !label(&result.scope)
        || result.errors.len() > 100
        || result.errors.iter().any(|error| !label(error))
    {
        return Err("invalid enumeration scope or errors".into());
    }
    if items.len() > 100 {
        result
            .errors
            .push("Enumeration exceeded 100 entries".into());
    }
    for (index, value) in items.into_iter().take(100).enumerate() {
        match listed(value) {
            Ok(item) => result.items.push(item),
            Err(error) => result.errors.push(format!("Entry {}: {error}", index + 1)),
        }
    }
    Ok(result)
}

fn validate(result: &protocol::Fetched) -> Result<(), String> {
    for text in [&result.id, &result.scope]
        .into_iter()
        .chain(&result.errors)
    {
        if !label(text) {
            return Err("expected nonempty single-line identity, scope and errors of at most 1024 bytes each".into());
        }
    }
    if result.artifacts.is_empty() && result.errors.is_empty() {
        return Err("a fetcher must supply an artifact or report incomplete coverage".into());
    }
    if result.artifacts.len() > 100 || result.errors.len() > 100 {
        return Err("a fetcher can supply at most 100 artifacts and 100 errors".into());
    }
    let mut names = BTreeSet::new();
    for artifact in &result.artifacts {
        let name = &artifact.name;
        if name.is_empty()
            || name.len() > 64
            || !name
                .bytes()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || b"-_".contains(&c))
            || !names.insert(name)
        {
            return Err("expected unique artifact names of 1 to 64 lowercase ASCII letters, digits, hyphens or underscores".into());
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::inventory;
    use serde_json::json;

    #[test]
    fn discovery_preserves_bounded_results_and_reports_overflow() -> Result<(), String> {
        let item = json!({"id":"a","revision":"r","url":"https://example.org/a"});
        let result = inventory(json!({"scope":"all","items":vec![item;101],"errors":[]}))?;
        assert_eq!(result.items.len(), 100);
        assert_eq!(result.errors, ["Enumeration exceeded 100 entries"]);
        Ok(())
    }

    #[test]
    fn malformed_evidence_never_becomes_a_deferred_read() -> Result<(), String> {
        let mut item = json!({"id":"a","revision":"r","url":"https://example.org/a"});
        let mut items = vec![];
        for invalid in [
            json!(null),
            json!([]),
            json!({"id":"a","scope":"title","artifacts":[],"errors":[]}),
        ] {
            item["evidence"] = invalid;
            items.push(item.clone());
        }
        item["evidence"]["errors"] = json!(["no title"]);
        items.push(item);
        let result = inventory(json!({"scope":"all","items":items,"errors":[]}))?;
        assert_eq!(result.errors.len(), 3);
        assert_eq!(result.items.len(), 1);
        assert_eq!(
            result.items[0]
                .evidence
                .as_ref()
                .ok_or("missing inline evidence")?
                .errors,
            ["no title"]
        );
        Ok(())
    }
}
