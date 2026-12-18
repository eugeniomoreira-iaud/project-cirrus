//! Help → Check for updates: asks GitHub for the latest release, only on request.

use std::sync::mpsc::{channel, Receiver};

use eframe::egui;

/// GitHub `owner/name`; changes with the repo rename (round 15 Task 7).
const REPO: &str = "eugeniomoreira-iaud/project-nebula";

#[derive(Debug, PartialEq)]
pub(crate) struct Answer {
    text: String,
    /// The release page, when there is a newer version.
    url: Option<String>,
}

#[derive(Default)]
pub(crate) struct UpdateCheck {
    pending: Option<Receiver<Answer>>,
    answer: Option<Answer>,
}

impl UpdateCheck {
    pub(crate) fn start(&mut self, ctx: &egui::Context) {
        if self.pending.is_some() {
            return;
        }
        let (tx, rx) = channel();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let answer = fetch()
                .and_then(|json| read(&json, env!("CARGO_PKG_VERSION")))
                .unwrap_or_else(|error| Answer {
                    text: format!("Could not check for updates: {error}"),
                    url: None,
                });
            let _ = tx.send(answer);
            ctx.request_repaint();
        });
        self.pending = Some(rx);
        self.answer = None;
    }

    pub(crate) fn show(&mut self, ctx: &egui::Context) {
        if let Some(answer) = self.pending.as_ref().and_then(|rx| rx.try_recv().ok()) {
            self.pending = None;
            self.answer = Some(answer);
        }
        let Some(answer) = &self.answer else { return };
        let mut open = true;
        egui::Window::new("Check for updates")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
            .show(ctx, |ui| {
                ui.label(&answer.text);
                if let Some(url) = &answer.url {
                    ui.hyperlink_to("Open the download page", url);
                }
            });
        if !open {
            self.answer = None;
        }
    }
}

/// `curl` ships with Windows and macOS, so no HTTP crate is needed.
fn fetch() -> Result<String, String> {
    let mut curl = std::process::Command::new("curl");
    curl.args([
        "-fsSL",
        "--max-time",
        "10",
        "-A",
        "nebula",
        &format!("https://api.github.com/repos/{REPO}/releases/latest"),
    ]);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        curl.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    let output = curl.output().map_err(|error| error.to_string())?;
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).trim().to_owned());
    }
    String::from_utf8(output.stdout).map_err(|error| error.to_string())
}

fn version(tag: &str) -> Option<[u64; 3]> {
    let mut parts = tag.strip_prefix('v').unwrap_or(tag).split('.');
    let mut next = || parts.next()?.parse().ok();
    let version = [next()?, next()?, next()?];
    parts.next().is_none().then_some(version)
}

fn read(json: &str, current: &str) -> Result<Answer, String> {
    let release: serde_json::Value =
        serde_json::from_str(json).map_err(|error| error.to_string())?;
    let tag = release["tag_name"].as_str().ok_or("no release tag")?;
    let latest = version(tag).ok_or_else(|| format!("unknown release tag {tag}"))?;
    let newer = latest > version(current).ok_or("unknown own version")?;
    // Only ever link to this repository, whatever the reply says.
    let url = release["html_url"]
        .as_str()
        .filter(|url| url.starts_with(&format!("https://github.com/{REPO}/")));
    Ok(if newer {
        Answer {
            text: format!("Nebula {tag} is available. You have v{current}."),
            url: url.map(str::to_owned),
        }
    } else {
        Answer {
            text: format!("Nebula v{current} is up to date."),
            url: None,
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reply(tag: &str) -> String {
        format!(
            r#"{{"tag_name":"{tag}","html_url":"https://github.com/{REPO}/releases/tag/{tag}"}}"#
        )
    }

    #[test]
    fn only_a_newer_release_is_offered() {
        let newer = read(&reply("v0.10.0"), "0.3.0").unwrap();
        assert!(newer.url.unwrap().ends_with("v0.10.0"));
        for tag in ["v0.3.0", "v0.2.9"] {
            assert_eq!(read(&reply(tag), "0.3.0").unwrap().url, None);
        }
    }

    #[test]
    fn bad_replies_are_errors_and_foreign_links_dropped() {
        assert!(read("{}", "0.3.0").is_err());
        assert!(read(&reply("dev-20261214"), "0.3.0").is_err());
        let foreign = r#"{"tag_name":"v9.0.0","html_url":"https://example.com/x"}"#;
        assert_eq!(read(foreign, "0.3.0").unwrap().url, None);
    }
}
