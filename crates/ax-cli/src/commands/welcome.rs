//! `ax` with no arguments: the logo and where to start. Changes nothing.

use crate::commands::resolve_project_root;
use crate::ui::{accent, dim, ok_line, print_banner, warn_line};

/// One suggested command and what it does.
struct Step {
    command: &'static str,
    what: &'static str,
}

const SETUP: &[Step] = &[
    Step {
        command: "ax install",
        what: "Connect ax to your agents (Cursor, Claude Code, ...)",
    },
    Step {
        command: "ax init",
        what: "Index this project",
    },
];

const DAILY: &[Step] = &[
    Step {
        command: "ax status",
        what: "Index statistics",
    },
    Step {
        command: "ax explore \"auth flow\"",
        what: "Ask the code graph a question",
    },
    Step {
        command: "ax callers <symbol>",
        what: "Who calls this symbol?",
    },
    Step {
        command: "ax doctor",
        what: "Check this installation",
    },
];

pub fn run() -> Result<(), String> {
    let root = resolve_project_root(None);
    let indexed = ax_context::directory::is_initialized(&root);
    if !print_banner(env!("CARGO_PKG_VERSION")) {
        println!("ax {}", env!("CARGO_PKG_VERSION"));
    }
    print!("{}", render(indexed, &root.display().to_string()));
    Ok(())
}

fn render(indexed: bool, root: &str) -> String {
    let mut out = String::from("\n");
    if indexed {
        out.push_str(&ok_line(format!("Indexed project: {}", dim(root))));
    } else {
        out.push_str(&warn_line(format!(
            "No index in this directory yet. Run {} to create one.",
            accent("ax init")
        )));
    }
    out.push_str("\n\n");
    // An indexed project needs the daily commands first; a new one the setup.
    let sections: [(&str, &[Step]); 2] = if indexed {
        [("Everyday", DAILY), ("Setup", SETUP)]
    } else {
        [("Get started", SETUP), ("Then", DAILY)]
    };
    let width = SETUP
        .iter()
        .chain(DAILY)
        .map(|s| s.command.len())
        .max()
        .unwrap_or(0);
    for (title, steps) in sections {
        out.push_str(&format!("{title}\n"));
        for step in steps {
            let pad = " ".repeat(width - step.command.len());
            out.push_str(&format!(
                "  {}{pad}   {}\n",
                accent(step.command),
                dim(step.what)
            ));
        }
        out.push('\n');
    }
    out.push_str(&format!("{} lists every command.\n", accent("ax --help")));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plain(text: &str) -> String {
        console::strip_ansi_codes(text).into_owned()
    }

    #[test]
    fn new_directory_is_pointed_at_setup_first() {
        let text = plain(&render(false, "/tmp/project"));
        assert!(text.contains("No index in this directory yet"));
        let setup = text.find("ax install").unwrap();
        let daily = text.find("ax status").unwrap();
        assert!(setup < daily);
    }

    #[test]
    fn indexed_project_shows_everyday_commands_first() {
        let text = plain(&render(true, "/tmp/project"));
        assert!(text.contains("Indexed project: /tmp/project"));
        let setup = text.find("ax install").unwrap();
        let daily = text.find("ax status").unwrap();
        assert!(daily < setup);
    }

    #[test]
    fn descriptions_line_up_in_one_column() {
        let text = plain(&render(false, "/tmp/project"));
        let columns: Vec<usize> = SETUP
            .iter()
            .chain(DAILY)
            .map(|step| {
                let line = text.lines().find(|l| l.contains(step.what)).unwrap();
                line.find(step.what).unwrap()
            })
            .collect();
        assert!(columns.windows(2).all(|w| w[0] == w[1]), "{columns:?}");
    }
}
