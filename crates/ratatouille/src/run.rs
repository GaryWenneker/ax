use std::io::{self, Write};
use std::process::{Command, Stdio};

use crate::Step;

pub fn run_steps(steps: &[Step]) -> io::Result<i32> {
    for step in steps {
        println!();
        println!("==> {}", step.label);
        let _interrupt = IgnoreSigint::install();
        let mut command = Command::new(&step.program);
        command
            .args(&step.args)
            .current_dir(&step.cwd)
            .stdin(Stdio::inherit())
            .stdout(Stdio::inherit())
            .stderr(Stdio::inherit());
        restore_default_sigint(&mut command);
        let mut child = command.spawn().map_err(|error| {
            io::Error::new(
                error.kind(),
                format!("could not start {} ({}): {error}", step.label, step.program),
            )
        })?;
        let status = child.wait()?;
        let code = status.code().unwrap_or(1);
        if code != 0 {
            let _ = writeln!(io::stderr(), "{} failed with exit {code}", step.label);
            return Ok(code);
        }
    }
    Ok(0)
}

/// A child inherits an ignored signal across exec, so the SIG_IGN installed
/// below would make Ctrl+C reach the child as a no-op. Put the default
/// action back in the child between fork and exec.
fn restore_default_sigint(command: &mut Command) {
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        // SAFETY: signal() is async-signal-safe, so it may run in the child
        // between fork and exec.
        unsafe {
            command.pre_exec(|| {
                libc::signal(libc::SIGINT, libc::SIG_DFL);
                Ok(())
            });
        }
    }
    #[cfg(not(unix))]
    let _ = command;
}

struct IgnoreSigint;

impl IgnoreSigint {
    fn install() -> Self {
        // SIGINT reaches the whole foreground group. Ignore it in this process
        // so Ctrl+C stops only the child (which gets the default action back,
        // see `restore_default_sigint`) and the menu can come back.
        #[cfg(unix)]
        unsafe {
            libc::signal(libc::SIGINT, libc::SIG_IGN);
        }
        Self
    }
}

impl Drop for IgnoreSigint {
    fn drop(&mut self) {
        #[cfg(unix)]
        unsafe {
            libc::signal(libc::SIGINT, libc::SIG_DFL);
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    /// The child must start with the default SIGINT action, so Ctrl+C stops
    /// it. A shell that starts with SIGINT ignored cannot undo that, so
    /// `kill -INT $$` only ends it when the default action was inherited.
    #[test]
    fn steps_start_with_the_default_sigint_action() {
        let step = Step {
            label: "sigint probe".into(),
            program: "sh".into(),
            args: vec!["-c".into(), "kill -INT $$; exit 0".into()],
            cwd: std::env::temp_dir(),
        };
        let code = run_steps(&[step]).unwrap();
        assert_ne!(code, 0, "the child ignored SIGINT");
    }
}
