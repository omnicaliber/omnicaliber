use clap::CommandFactory;
use serde_json::{Value, json};

fn describe(command: &clap::Command, path: &str, rows: &mut Vec<Value>) {
    rows.push(json!({
        "command": path,
        "about": command.get_about().map(ToString::to_string),
        "help": command.clone().render_long_help().to_string(),
    }));
    for arg in command.get_arguments().filter(|a| !a.is_hide_set()) {
        let Some(name) = arg.get_long() else { continue };
        if matches!(
            arg.get_action(),
            clap::ArgAction::Help | clap::ArgAction::Version
        ) {
            continue;
        }
        let conflicts = command
            .get_arg_conflicts_with(arg)
            .into_iter()
            .filter_map(clap::Arg::get_long)
            .collect::<Vec<_>>();
        rows.push(json!({
            "command": path, "name": name,
            "help": arg.get_long_help().or_else(|| arg.get_help()).map(ToString::to_string),
            "values": arg.get_value_names().filter(|_| arg.get_action().takes_values()).map(|names| names.iter().map(ToString::to_string).collect::<Vec<_>>()),
            "conflicts": conflicts,
        }));
    }
    for sub in command
        .get_subcommands()
        .filter(|c| !c.is_hide_set() && c.get_name() != "help")
    {
        describe(sub, &format!("{path} {}", sub.get_name()), rows);
    }
}

#[test]
#[ignore = "scripts/project_checks/cli.py supplies the example arguments"]
fn inspect_examples() -> Result<(), Box<dyn std::error::Error>> {
    let mut command = crate::plugin_cli::Command::command();
    command.build();
    let mut rows = Vec::new();
    describe(&command, command.get_name(), &mut rows);
    let input = std::fs::read(std::env::var("OMNICALIBER_EXAMPLES")?)?;
    let examples: Vec<Vec<String>> = serde_json::from_slice(&input)?;
    let errors = examples
        .into_iter()
        .map(|argv| {
            command
                .clone()
                .try_get_matches_from(argv)
                .err()
                .filter(clap::Error::use_stderr)
                .map(|error| error.to_string())
        })
        .collect::<Vec<_>>();
    println!("PROJECT_CHECKS {}", json!({"rows": rows, "errors": errors}));
    Ok(())
}
