//! Typed scalar and record inputs captured through the host's managed services.
use super::{EvidenceRef, NativeCheck};
use crate::{
    artifacts::{
        evidence::Snapshot,
        structured::{RecordLocation, ScalarValue},
    },
    plugins::{Cancellation, Host, facts::PreparedFacts},
};
use std::{collections::BTreeMap, path::Path, sync::Arc};

/// A named scalar selection, optionally repeated over selected records.
#[derive(Clone, Debug)]
pub struct Request {
    /// Policy source role, or `primary`.
    pub source: String,
    /// Record selector; absent selects fields from the document root.
    pub records: Option<String>,
    /// Rule-local aliases mapped to scalar selectors relative to each record.
    pub fields: BTreeMap<String, String>,
}

/// A selected field; missing or malformed fields have no evidence or address.
#[derive(Clone, Debug)]
pub struct Field {
    /// Selected scalar state, without implicit conversion.
    pub value: ScalarValue,
    /// Original logical address and precision for a present cell.
    pub address: Option<RecordLocation>,
    evidence: Option<EvidenceRef>,
}
impl Field {
    /// An invocation-owned reference, absent when no cell was captured.
    #[must_use]
    pub fn evidence(&self) -> Option<EvidenceRef> {
        self.evidence.clone()
    }
}

/// One enumerated record with usable fields and explicit extraction failures.
#[derive(Clone, Debug)]
pub struct Record {
    /// JSON Pointer to the record in the captured document.
    pub pointer: String,
    /// Fields keyed by request alias.
    pub fields: BTreeMap<String, Field>,
    /// Failed selections or invalid record shape.
    pub errors: Vec<String>,
}

/// A captured scalar or record projection.
pub struct Input {
    snapshot: Snapshot,
    identity: String,
    complete: bool,
    fields: BTreeMap<String, Field>,
    records: Vec<Record>,
}
impl Input {
    /// Original captured bytes.
    #[must_use]
    pub fn snapshot(&self) -> &Snapshot {
        &self.snapshot
    }
    /// Identity includes the snapshot and full selection.
    #[must_use]
    pub fn identity(&self) -> &str {
        &self.identity
    }
    /// Whether enumeration finished; record errors can still exist.
    #[must_use]
    pub fn complete(&self) -> bool {
        self.complete
    }
    /// Root fields for a scalar request; empty for a record request.
    #[must_use]
    pub fn fields(&self) -> &BTreeMap<String, Field> {
        &self.fields
    }
    /// Enumerated records; empty for a scalar request.
    #[must_use]
    pub fn records(&self) -> &[Record] {
        &self.records
    }

    fn new(
        name: &str,
        facts: &PreparedFacts,
        invocation: &Arc<()>,
        snapshot: Snapshot,
    ) -> Result<Self, String> {
        let (cells, rows) = facts.structured()?;
        let mut fields: BTreeMap<_, _> = cells
            .iter()
            .map(|cell| {
                let evidence = facts.evidence().get(&cell.id);
                let field = Field {
                    value: cell.value.clone(),
                    address: evidence.and_then(|e| e.structured.clone()),
                    evidence: evidence.map(|_| EvidenceRef {
                        input: name.into(),
                        identity: facts.identity().into(),
                        fact: cell.id.clone(),
                        invocation: Arc::clone(invocation),
                    }),
                };
                (cell.id.clone(), field)
            })
            .collect();
        let records = rows
            .iter()
            .map(|row| {
                let selected = row
                    .fields
                    .iter()
                    .map(|(alias, id)| {
                        fields
                            .remove(id)
                            .map(|field| (alias.clone(), field))
                            .ok_or_else(|| "missing projected field".to_owned())
                    })
                    .collect::<Result<_, String>>()?;
                Ok(Record {
                    pointer: row.pointer.clone(),
                    fields: selected,
                    errors: row.errors.clone(),
                })
            })
            .collect::<Result<_, String>>()?;
        Ok(Self {
            snapshot,
            identity: facts.identity().into(),
            complete: facts.complete(),
            fields,
            records,
        })
    }
}

/// A native check over named scalar and record inputs.
pub type StructuredCheck = NativeCheck<Input>;

impl Host {
    /// Capture JSON/YAML scalar and bounded record selections with shared services.
    /// Preparation errors remain observable alongside usable independent inputs.
    ///
    /// # Errors
    /// Rejects invalid names, roles, selectors, or request bounds before capture.
    pub async fn prepare_structured_check(
        &self,
        rule: &str,
        path: &Path,
        requests: &BTreeMap<String, Request>,
        cancellation: &Cancellation,
    ) -> Result<StructuredCheck, String> {
        let requests = requests
            .iter()
            .map(|(name, request)| {
                (
                    name.clone(),
                    crate::config::plugins::FactInput {
                        capability: if request.records.is_some() {
                            "omnicaliber/structured-records@1"
                        } else {
                            "omnicaliber/structured-fields@1"
                        }
                        .into(),
                        source: request.source.clone(),
                        fields: request.fields.clone(),
                        records: request.records.clone(),
                        graph: None,
                    },
                )
            })
            .collect();
        crate::plugins::planning::validate_inputs(&requests)?;
        self.prepare_native_check(rule, path, &requests, cancellation, Input::new)
            .await
    }
}
