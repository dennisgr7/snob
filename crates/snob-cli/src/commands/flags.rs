//! `snob flags`: the development flags listed (`api::flags::Flags`) and
//! turned on, off or back to the build (`api::flags::FlagChange`). This file
//! prints what came back.

use anyhow::Result;
use snob_core::doc::flags::{Done, Flags};
use snob_core::flags::Source;
use snob_core::outcome::Outcome;
use snob_engine::api;
use snob_engine::api::flags::change::Request;

use crate::cli::{FlagsArgs, FlagsCommand};

pub async fn run(args: FlagsArgs) -> Result<Outcome> {
    let (request, json) = match args.command {
        None => {
            let told = crate::case::run::<api::flags::Flags>((), None).await?;
            print(&told, args.output.json)?;
            return Ok(Outcome::Ok);
        }
        Some(FlagsCommand::On(named)) => (Request::TurnOn(named.ids), named.output.json),
        Some(FlagsCommand::Off(named)) => (Request::TurnOff(named.ids), named.output.json),
        Some(FlagsCommand::Reset(reset)) => (Request::Reset(reset.ids), reset.output.json),
    };
    let told = crate::case::run::<api::flags::FlagChange>(request, None).await?;
    print(&told, json)?;
    Ok(Outcome::Ok)
}

fn print(told: &Flags, json: bool) -> Result<()> {
    if json {
        return crate::case::print_json(told);
    }
    crate::ui::say!("{}", table(told));
    if told.done != Done::Shown {
        let held: Vec<&str> = told
            .flags
            .iter()
            .filter(|flag| flag.from == Source::Environment)
            .map(|flag| flag.id)
            .collect();
        if !held.is_empty() {
            crate::ui::warn(&format!(
                "kept, but SNOB_FLAGS in the environment still decides {}",
                held.join(", ")
            ));
        }
    }
    Ok(())
}

/// A flag a line: its id, on or off, where that came from, what it shows;
/// then whether they can change.
fn table(told: &Flags) -> String {
    let wide = told
        .flags
        .iter()
        .map(|flag| flag.id.len())
        .max()
        .unwrap_or(0);
    let mut lines: Vec<String> = told
        .flags
        .iter()
        .map(|flag| {
            let from = match flag.from {
                Source::Build => "as built",
                Source::File => "kept",
                Source::Environment => "environment",
            };
            let on = if flag.on { "on" } else { "off" };
            format!("{:<wide$}  {on:<3}  {from:<11}  {}", flag.id, flag.shows)
        })
        .collect();
    lines.push(String::new());
    lines.push(if told.fixed {
        "This is a released snob: its flags are what it ships, and none can be changed.".into()
    } else {
        "\"snob flags on\", \"off\" and \"reset\" change what is kept; SNOB_FLAGS wins over it."
            .into()
    });
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_table_says_each_flag_and_whether_they_change() {
        let changed = table(&snob_core::doc::flags::changed());
        let first = changed.lines().next().unwrap();
        assert!(
            first.contains(" on ") && first.contains("kept"),
            "{changed}"
        );
        assert!(changed.contains("SNOB_FLAGS wins"), "{changed}");
        let fixed = table(&snob_core::doc::flags::fixed());
        assert!(
            fixed.contains(" off ") && fixed.contains("as built"),
            "{fixed}"
        );
        assert!(fixed.contains("released snob"), "{fixed}");
    }
}
