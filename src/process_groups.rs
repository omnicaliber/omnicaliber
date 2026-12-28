//! Stops every process that a plugin or extractor starts, not only the program
//! that core launched (ADR 0061).
//!
//! On Unix, each program runs in its own process group once the host calls
//! [`contain`]. Stopping the program then kills the group. A terminal sends its
//! signals only to the host's group, so a host that contains its programs must
//! handle those signals and call [`stop_all`] before it exits. Other hosts, such
//! as a Python interpreter, leave their programs in the group that they share.
use std::{collections::BTreeSet, sync::Mutex};
use tokio::process::{Child, Command};

struct Groups {
    contained: bool,
    stopped: bool,
    /// Leaders that nobody reaped yet, so their IDs can't name other groups.
    live: BTreeSet<u32>,
}

static GROUPS: Mutex<Groups> = Mutex::new(Groups {
    contained: false,
    stopped: false,
    live: BTreeSet::new(),
});

fn groups() -> std::sync::MutexGuard<'static, Groups> {
    // Each change is one assignment or set operation, so a panic leaves no
    // partial state.
    GROUPS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Give each program that starts from now on its own process group. Call this
/// only from a host that calls [`stop_all`] when a signal ends it. It has no
/// effect on platforms without process groups.
pub fn contain() {
    groups().contained = cfg!(unix);
}

/// Kill every contained program and its descendants, and start no more. Call it
/// once, when the host is about to exit.
pub fn stop_all() {
    let mut groups = groups();
    groups.stopped = true;
    for leader in &groups.live {
        kill(*leader);
    }
}

/// Run a command without piped output under the host's process group policy.
/// Cancelling the wait kills the program and its contained descendants.
///
/// # Errors
///
/// Returns an error if the command cannot start or the wait fails.
pub async fn status(command: &mut Command) -> std::io::Result<std::process::ExitStatus> {
    Program::spawn(command)?.wait().await
}

/// Start a contained program and return its input, output and exit future.
/// Drain stdout before awaiting the exit status. Dropping the future stops
/// the program and its contained descendants.
///
/// # Errors
///
/// Returns an error if spawning the program or opening either pipe fails.
pub fn duplex(
    command: &mut Command,
) -> std::io::Result<(
    tokio::process::ChildStdin,
    tokio::process::ChildStdout,
    impl Future<Output = std::io::Result<std::process::ExitStatus>> + Send + 'static + use<>,
)> {
    use std::process::Stdio;
    let mut program = Program::spawn(command.stdin(Stdio::piped()).stdout(Stdio::piped()))?;
    let input = program
        .child
        .stdin
        .take()
        .ok_or_else(|| std::io::Error::other("missing program input"))?;
    let output = program
        .child
        .stdout
        .take()
        .ok_or_else(|| std::io::Error::other("missing program output"))?;
    Ok((input, output, async move { program.wait().await }))
}

#[cfg(unix)]
fn kill(leader: u32) {
    if let Some(leader) = i32::try_from(leader)
        .ok()
        .and_then(rustix::process::Pid::from_raw)
    {
        // It fails only when the group is already gone.
        let _ = rustix::process::kill_process_group(leader, rustix::process::Signal::KILL);
    }
}

#[cfg(not(unix))]
fn kill(_: u32) {}

/// A running program. Dropping it kills the program and, when contained, its
/// descendants.
pub(crate) struct Program {
    pub(crate) child: Child,
    /// The group to kill, until the leader is reaped.
    group: Option<u32>,
}

impl Program {
    pub(crate) fn spawn(command: &mut Command) -> std::io::Result<Self> {
        // Hold the lock, so that `stop_all` can't miss a program that is starting.
        let mut groups = groups();
        if groups.stopped {
            return Err(std::io::Error::other("the host is exiting"));
        }
        #[cfg(unix)]
        if groups.contained {
            command.process_group(0);
        }
        let child = command.kill_on_drop(true).spawn()?;
        let group = child.id().filter(|_| groups.contained);
        groups.live.extend(group);
        Ok(Self { child, group })
    }

    /// Wait for the program to exit. Read its pipes to the end first: until this
    /// reaps the program, its ID still names the group that holds them open.
    pub(crate) async fn wait(&mut self) -> std::io::Result<std::process::ExitStatus> {
        let status = self.child.wait().await?;
        self.release();
        Ok(status)
    }

    /// Reap the program if it has exited.
    pub(crate) fn try_wait(&mut self) -> std::io::Result<Option<std::process::ExitStatus>> {
        let status = self.child.try_wait()?;
        if status.is_some() {
            self.release();
        }
        Ok(status)
    }

    /// Kill the program and its descendants, and reap the program.
    pub(crate) async fn kill(&mut self) -> std::io::Result<()> {
        if let Some(leader) = self.group {
            kill(leader);
        }
        let result = self.child.kill().await;
        self.release();
        result
    }

    fn release(&mut self) {
        if let Some(leader) = self.group.take() {
            groups().live.remove(&leader);
        }
    }
}

impl Drop for Program {
    fn drop(&mut self) {
        if let Some(leader) = self.group {
            kill(leader);
        }
        self.release();
    }
}
