//! What `/` offers, gathered from where the CLI keeps it.
//!
//! The terminal panel gets this for free: the TUI on the far end draws its own
//! menu as soon as a slash is typed. The conversation view has no TUI to ask —
//! it is a textarea, and a textarea knows nothing — so the same menu is built
//! here, from the same places the CLI reads: the built-in commands, the
//! markdown commands in `.claude/commands`, the skills in `.claude/skills`,
//! and whatever the installed plugins bring with them.
//!
//! Nothing here is authoritative. A command this misses is still typable, and
//! one it offers that the CLI has since dropped costs a prompt that comes back
//! unknown. That trade is deliberate: there is no interface on the CLI that
//! will enumerate these, and a menu that is nearly right is worth much more
//! than no menu at all.

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

use serde::Serialize;
use serde_json::Value;

/// One entry in the menu.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SlashCommand {
    /// Without the leading slash, exactly as it is typed: `review`,
    /// `frontend:build`.
    pub name: String,
    /// The one line the menu shows beside it. Absent for a file that carries
    /// no description and opens with nothing worth quoting.
    pub description: Option<String>,
    /// `builtin`, `project`, `user`, `skill` or `plugin` — what the menu
    /// groups and labels by.
    pub source: &'static str,
}

/// How deep a `commands` tree is walked. Nested directories become a `:`
/// prefix, and four levels is far past anything anyone nests by hand.
const COMMAND_DEPTH: usize = 4;

/// How deep a `skills` directory is searched. Three covers a skill of one's
/// own, a plugin's, and the `synced/<id>/<skill>` the account's own skills are
/// unpacked into.
const SKILL_DEPTH: usize = 3;

/// A ceiling on the whole menu, so a directory someone has pointed at a
/// checkout of ten thousand markdown files cannot stall the panel.
const MAX: usize = 600;

/// How much of a description is kept.
const DESC_CHARS: usize = 150;

/// A file larger than this is not read for its description: a command is a
/// page, and anything this size is something else.
const DESC_BYTES: u64 = 256 * 1024;

/// Everything `/` can offer in `cwd`, built-ins first and then each discovered
/// group in alphabetical order.
///
/// A name is only ever listed once — the first group to claim it wins, which
/// is the precedence the CLI itself applies: nothing shadows a built-in, and a
/// project's own command beats the same name in the home directory.
pub fn commands(cwd: Option<&str>) -> Vec<SlashCommand> {
    let mut out: Vec<SlashCommand> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();

    for (name, description) in BUILTIN {
        if seen.insert((*name).to_string()) {
            out.push(SlashCommand {
                name: (*name).to_string(),
                description: Some((*description).to_string()),
                source: "builtin",
            });
        }
    }

    let project = cwd
        .map(str::trim)
        .filter(|c| !c.is_empty())
        .map(|c| Path::new(c).join(".claude"));
    let user = dirs::home_dir().map(|home| home.join(".claude"));

    if let Some(root) = project.as_deref() {
        push(
            &mut out,
            &mut seen,
            from_commands(&root.join("commands")),
            "project",
        );
        push(
            &mut out,
            &mut seen,
            from_skills(&root.join("skills"), None),
            "skill",
        );
    }
    if let Some(root) = user.as_deref() {
        push(
            &mut out,
            &mut seen,
            from_commands(&root.join("commands")),
            "user",
        );
        push(
            &mut out,
            &mut seen,
            from_skills(&root.join("skills"), None),
            "skill",
        );
        push(
            &mut out,
            &mut seen,
            from_plugins(&root.join("plugins")),
            "plugin",
        );
    }

    out.truncate(MAX);
    out
}

/// Appends one group, sorted by name, dropping anything already listed.
fn push(
    out: &mut Vec<SlashCommand>,
    seen: &mut HashSet<String>,
    mut found: Vec<(String, Option<String>)>,
    source: &'static str,
) {
    found.sort_by(|a, b| a.0.cmp(&b.0));
    for (name, description) in found {
        if out.len() >= MAX {
            return;
        }
        if seen.insert(name.clone()) {
            out.push(SlashCommand {
                name,
                description,
                source,
            });
        }
    }
}

/// Every `*.md` under a `commands` directory, as `name` or `dir:name`.
fn from_commands(dir: &Path) -> Vec<(String, Option<String>)> {
    let mut found = Vec::new();
    walk_commands(dir, &[], COMMAND_DEPTH, &mut found);
    found
}

fn walk_commands(
    dir: &Path,
    prefix: &[String],
    depth: usize,
    out: &mut Vec<(String, Option<String>)>,
) {
    if depth == 0 || out.len() >= MAX {
        return;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Some(name) = file_stem(&path) else {
            continue;
        };
        if path.is_dir() {
            if skip_dir(&name) {
                continue;
            }
            let mut deeper = prefix.to_vec();
            deeper.push(name);
            walk_commands(&path, &deeper, depth - 1, out);
        } else if path.extension().and_then(|e| e.to_str()) == Some("md") {
            let mut parts = prefix.to_vec();
            parts.push(name);
            out.push((parts.join(":"), describe(&path)));
        }
    }
}

/// Every directory holding a `SKILL.md`, by its own name — or by
/// `plugin:name` when it came from a plugin.
///
/// Searched rather than listed. A skill is not always a child of the `skills`
/// directory: the ones synced from an account land under `skills/synced/<a
/// long opaque id>/<skill>`, and a scan of the immediate children finds
/// nothing there at all. So a directory with no `SKILL.md` of its own is a
/// directory to look inside, and the skill is still named after the one that
/// holds the file — the levels on the way down are plumbing, not name.
fn from_skills(dir: &Path, plugin: Option<&str>) -> Vec<(String, Option<String>)> {
    let mut found = Vec::new();
    walk_skills(dir, plugin, SKILL_DEPTH, &mut found);
    found
}

fn walk_skills(
    dir: &Path,
    plugin: Option<&str>,
    depth: usize,
    out: &mut Vec<(String, Option<String>)>,
) {
    if depth == 0 || out.len() >= MAX {
        return;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let Some(name) = file_stem(&path) else {
            continue;
        };
        if skip_dir(&name) {
            continue;
        }
        let skill = path.join("SKILL.md");
        if !skill.is_file() {
            walk_skills(&path, plugin, depth - 1, out);
            continue;
        }
        out.push((qualify(plugin.unwrap_or_default(), &name), describe(&skill)));
    }
}

/// The commands and skills the installed plugins bring, named `plugin:thing`.
///
/// Read from `installed_plugins.json` rather than found by walking the plugin
/// root, because walking it offers the wrong answer. Most of what is under
/// there is `marketplaces/` — the catalogue of every plugin that *could* be
/// installed, hundreds of commands deep — and offering those would fill the
/// menu with things this session has never heard of. What is installed is
/// what that file says is installed.
///
/// A file that is missing, unreadable or shaped some other way means no
/// plugin rows. That is the honest answer: better an incomplete menu than one
/// full of commands that come back unknown.
fn from_plugins(root: &Path) -> Vec<(String, Option<String>)> {
    let mut found = Vec::new();
    let Ok(text) = fs::read_to_string(root.join("installed_plugins.json")) else {
        return found;
    };
    let Ok(config) = serde_json::from_str::<Value>(&text) else {
        return found;
    };
    let Some(plugins) = config.get("plugins").and_then(Value::as_object) else {
        return found;
    };

    for (key, installs) in plugins {
        // `name@marketplace`; the menu shows the name, which is what is typed.
        let (name, marketplace) = match key.split_once('@') {
            Some((name, market)) => (name, Some(market)),
            None => (key.as_str(), None),
        };
        if name.is_empty() {
            continue;
        }
        for dir in install_paths(root, installs, name, marketplace) {
            for (cmd, desc) in from_commands(&dir.join("commands")) {
                found.push((qualify(name, &cmd), desc));
            }
            found.extend(from_skills(&dir.join("skills"), Some(name)));
        }
    }
    found
}

/// Where one plugin's files are.
///
/// `installPath` where the record carries it, and the versioned directories
/// under `cache/<marketplace>/<plugin>` where it does not — an installation
/// written by a build that spelt the record differently is still an
/// installation, and the cache is where every one of them unpacks.
fn install_paths(
    root: &Path,
    installs: &Value,
    name: &str,
    marketplace: Option<&str>,
) -> Vec<PathBuf> {
    let mut paths: Vec<PathBuf> = installs
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|install| install.get("installPath").and_then(Value::as_str))
        .map(PathBuf::from)
        .filter(|path| path.is_dir())
        .collect();
    if !paths.is_empty() {
        return paths;
    }
    let Some(market) = marketplace else {
        return paths;
    };
    let versions = root.join("cache").join(market).join(name);
    if let Ok(entries) = fs::read_dir(&versions) {
        for entry in entries.flatten() {
            if entry.path().is_dir() {
                paths.push(entry.path());
            }
        }
    }
    paths
}

/// `plugin:thing`, unless there is no plugin to name it after.
fn qualify(plugin: &str, name: &str) -> String {
    if plugin.is_empty() {
        name.to_string()
    } else {
        format!("{plugin}:{name}")
    }
}

/// Directories that are never a command: version control, package trees, and
/// anything hidden.
fn skip_dir(name: &str) -> bool {
    name.starts_with('.') || name == "node_modules" || name == "target"
}

fn file_stem(path: &Path) -> Option<String> {
    path.file_stem()
        .and_then(|s| s.to_str())
        .map(str::to_string)
        .filter(|s| !s.is_empty())
}

/// The one line a command describes itself with: its frontmatter
/// `description`, and failing that the first line of prose it opens with.
fn describe(path: &Path) -> Option<String> {
    if fs::metadata(path).map(|m| m.len()).unwrap_or(0) > DESC_BYTES {
        return None;
    }
    let text = fs::read_to_string(path).ok()?;
    frontmatter_description(&text).or_else(|| opening_line(&text))
}

/// `description:` out of a leading `---` block.
///
/// Enough YAML to read a one-line value and a folded block, which is every
/// shape these files actually use — pulling a parser in for two forms would be
/// a dependency to read one field.
fn frontmatter_description(text: &str) -> Option<String> {
    let mut lines = text.lines();
    if lines.next()?.trim() != "---" {
        return None;
    }
    let mut body: Vec<String> = Vec::new();
    let mut folding = false;
    for line in lines {
        let trimmed = line.trim();
        if trimmed == "---" || trimmed == "..." {
            break;
        }
        if folding {
            // A folded value continues while the lines stay indented; the next
            // key at the top level ends it.
            if line.starts_with(char::is_whitespace) && !trimmed.is_empty() {
                body.push(trimmed.to_string());
                continue;
            }
            if trimmed.is_empty() {
                continue;
            }
            break;
        }
        let Some(value) = trimmed.strip_prefix("description:") else {
            continue;
        };
        let value = value.trim();
        if value == ">" || value == "|" || value == ">-" || value == "|-" {
            folding = true;
            continue;
        }
        body.push(value.to_string());
        break;
    }
    clean(&body.join(" "))
}

/// The first line that is prose: not a heading, not a fence, not blank.
fn opening_line(text: &str) -> Option<String> {
    let body = match text.strip_prefix("---") {
        // Past the frontmatter, so a file with one but no description is
        // described by what it says rather than by a stray YAML key.
        Some(rest) => rest
            .split_once("\n---")
            .map(|(_, after)| after)
            .unwrap_or(rest),
        None => text,
    };
    body.lines()
        .map(str::trim)
        .find(|line| !line.is_empty() && !line.starts_with('#') && !line.starts_with("```"))
        .and_then(clean)
}

/// One line, whitespace collapsed, clipped to something a menu row can hold.
fn clean(text: &str) -> Option<String> {
    let mut out = String::new();
    for word in text.split_whitespace() {
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(word);
    }
    let out = out.trim_matches(['"', '\'']).trim().to_string();
    if out.is_empty() {
        return None;
    }
    if out.chars().count() <= DESC_CHARS {
        return Some(out);
    }
    let cut: String = out.chars().take(DESC_CHARS).collect();
    Some(format!("{}…", cut.trim_end()))
}

/// The commands the CLI ships with.
///
/// Written down rather than asked for: there is no interface that will list
/// them. The cost of this drifting is one menu row, and the list is ordered
/// the way it reads rather than alphabetically — the ones reached for daily
/// first.
const BUILTIN: &[(&str, &str)] = &[
    ("clear", "Clear the conversation and start fresh"),
    ("compact", "Summarise the conversation to free up context"),
    ("context", "Show what is taking up the context window"),
    ("model", "Change the model this session uses"),
    ("cost", "Show what this session has spent so far"),
    ("usage", "Show plan usage and limits"),
    ("status", "Show the session's version, account and settings"),
    ("resume", "Resume a past conversation"),
    ("rewind", "Go back to an earlier point in the conversation"),
    ("agents", "Create and manage subagents"),
    ("todos", "Show the current todo list"),
    ("tasks", "Show background tasks and watches"),
    ("memory", "Edit the CLAUDE.md memory files"),
    ("init", "Write a CLAUDE.md describing this codebase"),
    ("review", "Review a pull request"),
    (
        "security-review",
        "Review the pending changes for security problems",
    ),
    ("permissions", "Manage tool permissions"),
    ("hooks", "Configure hooks that run around tool calls"),
    ("mcp", "Manage MCP servers and their authentication"),
    ("plugin", "Install and manage plugins"),
    ("config", "Open the settings panel"),
    ("statusline", "Set up the status line"),
    ("output-style", "Change the output style"),
    ("vim", "Toggle vim keybindings"),
    ("terminal-setup", "Set the terminal up for multi-line input"),
    ("ide", "Connect to an IDE"),
    (
        "install-github-app",
        "Install the GitHub app for PR reviews",
    ),
    ("add-dir", "Add another working directory to this session"),
    ("bashes", "Show background shells"),
    (
        "export",
        "Export this conversation to a file or the clipboard",
    ),
    (
        "artifacts",
        "Show the artifacts published from this account",
    ),
    ("doctor", "Check the installation for problems"),
    ("bug", "Report a problem with Claude Code"),
    ("release-notes", "Show what changed in recent versions"),
    ("privacy-settings", "Open the privacy settings"),
    ("upgrade", "Upgrade the plan"),
    ("login", "Sign in to a different account"),
    ("logout", "Sign out of this account"),
    ("help", "List the commands this session knows"),
    ("exit", "End the session"),
];

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};

    fn scratch(tag: &str) -> PathBuf {
        static N: AtomicU32 = AtomicU32::new(0);
        let dir = std::env::temp_dir().join(format!(
            "fleetview-slash-{}-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed),
            tag
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("temp dir");
        dir
    }

    fn write(path: &Path, body: &str) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, body).unwrap();
    }

    #[test]
    fn a_nested_command_is_named_by_its_directory() {
        let root = scratch("nested");
        let commands = root.join(".claude/commands");
        write(
            &commands.join("ship.md"),
            "---\ndescription: Ship it\n---\n\nBody.",
        );
        write(&commands.join("db/migrate.md"), "Run the migrations.\n");

        let found = from_commands(&commands);
        let mut names: Vec<&str> = found.iter().map(|(n, _)| n.as_str()).collect();
        names.sort();
        assert_eq!(names, vec!["db:migrate", "ship"]);

        let ship = found.iter().find(|(n, _)| n == "ship").unwrap();
        assert_eq!(ship.1.as_deref(), Some("Ship it"));
        let migrate = found.iter().find(|(n, _)| n == "db:migrate").unwrap();
        assert_eq!(
            migrate.1.as_deref(),
            Some("Run the migrations."),
            "a file with no frontmatter is described by what it opens with"
        );

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn a_folded_description_is_read_as_one_line() {
        let text = "---\nname: thing\ndescription: >\n  First part\n  second part\nmodel: opus\n---\n\n# Thing\n";
        assert_eq!(
            frontmatter_description(text).as_deref(),
            Some("First part second part")
        );
    }

    #[test]
    fn a_skill_is_offered_by_its_directory_name() {
        let root = scratch("skills");
        let skills = root.join("skills");
        write(
            &skills.join("dataviz/SKILL.md"),
            "---\ndescription: Draw charts\n---\n",
        );
        // No SKILL.md, so not a skill.
        fs::create_dir_all(skills.join("notes")).unwrap();

        let found = from_skills(&skills, None);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].0, "dataviz");
        assert_eq!(found[0].1.as_deref(), Some("Draw charts"));

        let qualified = from_skills(&skills, Some("acme"));
        assert_eq!(qualified[0].0, "acme:dataviz");

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn a_synced_skill_is_found_under_the_id_it_was_unpacked_into() {
        let root = scratch("synced");
        let skills = root.join("skills");
        write(
            &skills.join("synced/4f1e-bc71/pdf/SKILL.md"),
            "---
description: Read and write PDFs
---
",
        );

        let found = from_skills(&skills, None);
        assert_eq!(
            found.iter().map(|(n, _)| n.as_str()).collect::<Vec<_>>(),
            vec!["pdf"],
            "the levels on the way down are plumbing, not name"
        );
        assert_eq!(found[0].1.as_deref(), Some("Read and write PDFs"));

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn the_search_for_skills_stops_before_it_walks_a_repository() {
        let root = scratch("deep");
        // Four levels down, which is past anything a skill tree does.
        write(
            &root.join("a/b/c/d/SKILL.md"),
            "Too deep.
",
        );
        assert!(from_skills(&root, None).is_empty());

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn only_the_plugins_that_are_installed_are_offered() {
        let root = scratch("plugins");
        // Installed, and its files where the record says they are.
        let install = root.join("cache/acme/deploy/1.2.0");
        write(
            &install.join("commands/ship.md"),
            "---
description: Ship the thing
---
",
        );
        write(
            &install.join("skills/audit/SKILL.md"),
            "Audit everything.
",
        );
        // In the catalogue, but not installed: hundreds of these sit under a
        // marketplace, and not one of them is a command this session knows.
        write(
            &root.join("marketplaces/acme/plugins/unrelated/commands/nope.md"),
            "Not installed.
",
        );
        write(
            &root.join("installed_plugins.json"),
            &format!(
                "{{\"version\":2,\"plugins\":{{\"deploy@acme\":[{{\"installPath\":{:?}}}]}}}}",
                install.to_string_lossy()
            ),
        );

        let mut found = from_plugins(&root);
        found.sort_by(|a, b| a.0.cmp(&b.0));
        let names: Vec<&str> = found.iter().map(|(n, _)| n.as_str()).collect();
        assert_eq!(names, vec!["deploy:audit", "deploy:ship"]);

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn an_installation_with_no_path_is_found_in_the_cache() {
        let root = scratch("cached");
        write(
            &root.join("cache/acme/deploy/1.2.0/commands/ship.md"),
            "Ship it.
",
        );
        write(
            &root.join("installed_plugins.json"),
            "{\"version\":2,\"plugins\":{\"deploy@acme\":[{\"scope\":\"user\"}]}}",
        );

        let found = from_plugins(&root);
        assert_eq!(
            found.iter().map(|(n, _)| n.as_str()).collect::<Vec<_>>(),
            vec!["deploy:ship"]
        );

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn no_record_of_what_is_installed_means_no_plugin_rows() {
        let root = scratch("unlisted");
        write(
            &root.join("marketplaces/acme/plugins/thing/commands/nope.md"),
            "Not installed.
",
        );
        assert!(from_plugins(&root).is_empty());

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn nothing_discovered_still_leaves_the_builtins() {
        let found = commands(Some("Z:\\no\\such\\place"));
        assert!(found.iter().any(|c| c.name == "clear"));
        assert!(found.iter().all(|c| !c.name.starts_with('/')));
    }

    #[test]
    fn a_name_is_listed_once() {
        let root = scratch("dupes");
        let commands_dir = root.join(".claude/commands");
        write(&commands_dir.join("ship.md"), "One.\n");
        write(&commands_dir.join("ship.md"), "One.\n");

        let found = from_commands(&commands_dir);
        assert_eq!(found.len(), 1);

        let all = commands(root.to_str());
        let ships = all.iter().filter(|c| c.name == "ship").count();
        assert_eq!(ships, 1);

        let _ = fs::remove_dir_all(&root);
    }
}
