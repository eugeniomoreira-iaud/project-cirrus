use std::fs;
use std::path::{Path, PathBuf};

const LITERALS: &[&str] = &[
    "Color32::from_rgb",
    "Color32::from_rgba",
    "Color32::from_gray",
    "Color32::WHITE",
    "Color32::BLACK",
    "Color32::RED",
    "Color32::YELLOW",
    "[170",
    "[0.82",
];

/// (file name, line substring) pairs where a colour literal is data, not chrome.
const ALLOWED: &[(&str, &str)] = &[
    ("viewport.rs", "Color32::WHITE"),
    ("class_tree.rs", "Color32::from_rgb("),
    ("export_dialog.rs", "Color32::from_rgb("),
    ("classes.rs", "[170"),
    ("class_tree.rs", "[170"),
];

fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            rust_files(&path, out);
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            out.push(path);
        }
    }
}

fn src_files() -> Vec<PathBuf> {
    let mut files = Vec::new();
    rust_files(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("src"),
        &mut files,
    );
    files
}

fn file_name(path: &Path) -> &str {
    path.file_name().unwrap().to_str().unwrap()
}

#[test]
fn no_colour_literals_outside_theme() {
    let mut hits = Vec::new();
    for path in src_files() {
        let name = file_name(&path);
        if name == "theme.rs" {
            continue;
        }
        for (index, line) in fs::read_to_string(&path).unwrap().lines().enumerate() {
            let literal = LITERALS.iter().any(|literal| line.contains(literal));
            let allowed = ALLOWED
                .iter()
                .any(|(file, text)| *file == name && line.contains(text));
            if literal && !allowed {
                hits.push(format!("{name}:{}: {}", index + 1, line.trim()));
            }
        }
    }
    assert!(
        hits.is_empty(),
        "colour literals outside theme.rs:\n{}",
        hits.join("\n")
    );
}

/// Joins `line` with following lines until its parentheses balance.
fn call_text(lines: &[&str], index: usize, start: usize) -> String {
    let mut call = lines[index][start..].to_owned();
    let mut next = index + 1;
    while call.matches('(').count() > call.matches(')').count() && next < lines.len() {
        call.push_str(lines[next].trim());
        next += 1;
    }
    call
}

// ponytail: text scan, not a parser; a hint passed as a variable is trusted. Upgrade to syn if call shapes change.
#[test]
fn icon_buttons_have_tooltips() {
    let mut problems = Vec::new();
    for path in src_files() {
        let name = file_name(&path);
        if name != "panels.rs" && name != "class_tree.rs" {
            continue;
        }
        let text = fs::read_to_string(&path).unwrap();
        let lines: Vec<&str> = text.lines().collect();
        for (index, line) in lines.iter().enumerate() {
            let at = format!("{name}:{}", index + 1);
            if line.contains("fn icon_button(") {
                continue;
            }
            if let Some(start) = line.find("icon_button(") {
                let call = call_text(&lines, index, start);
                let args = call["icon_button(".len()..].split(')').next().unwrap_or("");
                let hint = args
                    .rsplit(',')
                    .find(|part| !part.trim().is_empty())
                    .unwrap_or("")
                    .trim();
                if hint.is_empty() || hint == "\"\"" {
                    problems.push(format!("{at}: icon_button without a hint"));
                }
            }
            if let Some(start) = line.find("selectable_label(") {
                let call = call_text(&lines, index, start);
                if call.contains("icon_text(") || call.contains("icons::") {
                    let end = lines.len().min(index + 6);
                    if !lines[index..end]
                        .iter()
                        .any(|l| l.contains("on_hover_text"))
                    {
                        problems.push(format!("{at}: icon selectable_label without on_hover_text"));
                    }
                }
            }
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

#[test]
fn keyboard_map_is_bound_or_logged() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let design = fs::read_to_string(root.join("docs/design/design-system.md")).unwrap();
    let section = design
        .split("## 13.")
        .nth(1)
        .and_then(|rest| rest.split("## 14.").next())
        .unwrap();
    let commands = fs::read_to_string(root.join("crates/nebula-app/src/commands.rs")).unwrap();
    let log = fs::read_to_string(root.join("docs/design/divergences.md")).unwrap();
    let rows: Vec<Vec<&str>> = log
        .lines()
        .filter(|line| line.starts_with("| D-"))
        .map(|line| line.split('|').map(str::trim).collect())
        .collect();
    let mut keys = Vec::new();
    for line in section.lines().filter(|line| line.starts_with("| ")) {
        let cells: Vec<&str> = line.split('|').map(str::trim).collect();
        match cells[1] {
            "Command" => {}
            "Front / side / top" => keys.extend(["1", "3", "7"]),
            _ => keys.push(cells[2]),
        }
    }
    assert!(keys.len() > 20, "keyboard table not parsed: {keys:?}");
    for key in keys {
        // `Ctrl X` rows are written as `command_key!("X")`, so that the label
        // follows the platform; see `Command::shortcut_text`.
        let bound = commands.contains(&format!("\"{key}\""))
            || key
                .strip_prefix("Ctrl ")
                .is_some_and(|rest| commands.contains(&format!("command_key!(\"{rest}\")")));
        let logged = rows.iter().any(|row| {
            // Columns: "", ID, Plan, Board, Says, Does, Cause, Decision, Commit.
            row[4].contains(&format!("`{key}`")) && matches!(row[7], "defer" | "won't fix")
        });
        assert!(bound || logged, "{key} is neither bound nor logged");
    }
}
