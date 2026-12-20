use std::path::PathBuf;

use anyhow::Result;
use snob_core::outcome::Outcome;
use snob_engine::actions::fetch::{self, To};
use snob_engine::api::{self, Document as _};
use snob_engine::platform::files;

use crate::cli::FetchArgs;
use crate::output;
use crate::ui;

pub async fn run(args: FetchArgs) -> Result<Outcome> {
    fetch::checked(&args.url)?;
    let to = match (args.output, args.into) {
        (_, Some(dir)) => To::Dir(dir),
        (Some(path), None) if files::is_stdout(&path) => To::Stdout,
        (Some(path), None) => To::File(path),
        (None, None) if output::Presentation::detect(None).interactive => {
            To::Dir(PathBuf::from("."))
        }
        (None, None) => To::Stdout,
    };
    if to == To::Stdout {
        files::one_file_to_stdout(1)?;
    }
    let request = api::media::fetch::Request {
        url: args.url,
        to,
        user_agent: args.user_agent,
    };
    let fetched = crate::case::run::<api::media::Fetch>(request, None).await?;
    if args.json {
        ui::say!("{}", fetched.to_json());
    }
    if let Some(saved) = &fetched.saved {
        ui::info(&format!("Saved {saved}"));
    }
    Ok(Outcome::Ok)
}
