//! Local observations for offline decision cache comparisons.
use crate::{
    accounting::RequestContext,
    decision_cache::{Sharing, digest},
};
use serde_json::{Value, json};
use std::{
    fs::{File, OpenOptions},
    io::Write,
    path::Path,
    sync::Mutex,
    time::{SystemTime, UNIX_EPOCH},
};

pub(crate) struct Trace {
    file: Mutex<File>,
    salt: [u8; 32],
}

fn timestamp() -> Result<u64, String> {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|d| u64::try_from(d.as_micros()).ok())
        .ok_or_else(|| "invalid decision trace clock".into())
}

impl Trace {
    pub(crate) fn create(path: &Path, salt: [u8; 32], ttl: i64) -> Result<Self, String> {
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let file = options
            .open(path)
            .map_err(|_| "cannot create new decision trace")?;
        let trace = Self {
            file: Mutex::new(file),
            salt,
        };
        trace.write(
            &json!({"version":2,"start":timestamp()?,"ttl":ttl,"study":trace.id("study","")}),
        )?;
        Ok(trace)
    }

    fn id(&self, domain: &str, value: &str) -> String {
        digest(&[domain.as_bytes(), &[0], value.as_bytes(), &self.salt].concat())
    }

    fn write(&self, event: &Value) -> Result<(), String> {
        let mut file = self
            .file
            .lock()
            .map_err(|_| "decision trace lock poisoned")?;
        writeln!(file, "{event}").map_err(|_| "cannot write decision trace".into())
    }

    pub(crate) fn begin(
        &self,
        context: &RequestContext,
        key: &str,
        sharing: Sharing,
    ) -> Result<u64, String> {
        let id = crate::accounting::next_identity();
        self.write(
            &json!({"id":id,"start":timestamp()?,"key":self.id("request",key),
            "document":self.id("document",&context.artifact),"sharing":sharing}),
        )?;
        Ok(id)
    }

    pub(crate) fn finish(&self, id: u64, outcome: &str, usd: Option<f64>) -> Result<(), String> {
        self.write(&json!({"id":id,"end":timestamp()?,"outcome":outcome,"usd":usd}))
    }
}
