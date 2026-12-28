//! Asks GitHub whether there is a newer version. Nothing is sent but the question.

use std::time::Duration;

use toca_core::{Error, Result};

use crate::win;

/// Where Toca's source is. A copy of Toca without an address has nothing to ask and nowhere to
/// report a problem.
pub const HOME: &str = env!("CARGO_PKG_REPOSITORY");
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
/// The author's page.
pub const GITHUB: &str = "https://github.com/titaskumarkoley";

/// Who made Toca: the name and the mail address.
pub fn author() -> (&'static str, &'static str) {
    env!("CARGO_PKG_AUTHORS")
        .trim_end_matches('>')
        .split_once(" <")
        .unwrap_or_default()
}

/// Opens a file of the source on GitHub, such as `TERMS.md`.
pub fn read(file: &str) {
    win::open_url(&format!("{HOME}/blob/main/{file}"));
}

#[derive(Debug, Clone, PartialEq)]
pub struct Release {
    pub version: String,
    pub page: String,
}

/// `someone/toca`.
fn project() -> Option<&'static str> {
    HOME.strip_prefix("https://github.com/")
        .map(|p| p.trim_end_matches('/').trim_end_matches(".git"))
        .filter(|p| p.split('/').count() == 2)
}

pub fn is_possible() -> bool {
    project().is_some()
}

fn numbers(version: &str) -> Vec<u32> {
    version
        .trim_start_matches('v')
        .split(['.', '-', '+'])
        .map_while(|n| n.parse().ok())
        .collect()
}

/// The newest version, if it is newer than this one.
pub fn check() -> Result<Option<Release>> {
    let failed = |e: ureq::Error| Error::Other(format!("GitHub did not answer: {e}"));
    let Some(project) = project() else {
        return Ok(None);
    };
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(15)))
        .https_only(true)
        .build()
        .into();
    let mut answer = match agent
        .get(format!(
            "https://api.github.com/repos/{project}/releases/latest"
        ))
        .header("User-Agent", "Toca")
        .header("Accept", "application/vnd.github+json")
        .call()
    {
        Ok(a) => a,
        // Published, but without a release so far.
        Err(ureq::Error::StatusCode(404)) => return Ok(None),
        Err(e) => return Err(failed(e)),
    };
    let text = answer.body_mut().read_to_string().map_err(failed)?;
    let v: serde_json::Value = serde_json::from_str(&text)
        .map_err(|e| Error::Other(format!("GitHub's answer makes no sense: {e}")))?;
    let version = v["tag_name"].as_str().unwrap_or_default();
    Ok((numbers(version) > numbers(VERSION)).then(|| Release {
        version: version.trim_start_matches('v').to_string(),
        // Built here, not taken from the answer: only Toca's own page opens.
        page: format!("{}/releases/latest", HOME.trim_end_matches('/')),
    }))
}
