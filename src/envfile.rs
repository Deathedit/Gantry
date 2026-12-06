//! Reads and edits larp's `linux.env` (a shell file of `KEY="value"` lines)
//! without touching anything else in it: comments, order and unknown keys
//! stay exactly as the user wrote them.

use std::path::Path;

use anyhow::Context as _;

#[derive(Debug, Clone, Default)]
pub struct EnvFile {
    lines: Vec<String>,
}

impl EnvFile {
    /// A missing file reads as empty.
    pub fn load(path: &Path) -> anyhow::Result<Self> {
        match std::fs::read_to_string(path) {
            Ok(text) => Ok(Self {
                lines: text.lines().map(str::to_owned).collect(),
            }),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(e).with_context(|| format!("reading {}", path.display())),
        }
    }

    pub fn save(&self, path: &Path) -> anyhow::Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let mut text = self.lines.join("\n");
        text.push('\n');
        std::fs::write(path, text).with_context(|| format!("writing {}", path.display()))
    }

    /// The value of an active (uncommented) `KEY=...` line, unquoted, with
    /// `$HOME` / `${HOME}` expanded. The last assignment wins, as in a shell.
    pub fn get(&self, key: &str, home: &Path) -> Option<String> {
        self.lines
            .iter()
            .rev()
            .find_map(|line| assignment(line, key))
            .map(|raw| expand_home(&unquote(raw), home))
    }

    /// Sets `KEY="value"`: replaces the active line, else uncomments a
    /// `# KEY=` line in place, else appends.
    pub fn set(&mut self, key: &str, value: &str) {
        let line = format!("{key}=\"{}\"", escape(value));
        if let Some(i) = self.active_index(key) {
            self.lines[i] = line;
        } else if let Some(i) = self.commented_index(key) {
            self.lines[i] = line;
        } else {
            self.lines.push(line);
        }
    }

    /// Comments out the active `KEY=` line, so run.sh falls back to its default.
    pub fn unset(&mut self, key: &str) {
        while let Some(i) = self.active_index(key) {
            self.lines[i] = format!("# {}", self.lines[i].trim_start());
        }
    }

    fn active_index(&self, key: &str) -> Option<usize> {
        self.lines
            .iter()
            .rposition(|l| assignment(l, key).is_some())
    }

    fn commented_index(&self, key: &str) -> Option<usize> {
        self.lines.iter().position(|l| {
            l.trim_start()
                .strip_prefix('#')
                .is_some_and(|rest| assignment(rest, key).is_some())
        })
    }
}

/// The raw right-hand side if `line` is `KEY=...` (optionally `export KEY=...`).
fn assignment<'a>(line: &'a str, key: &str) -> Option<&'a str> {
    let line = line.trim_start();
    let line = line.strip_prefix("export ").unwrap_or(line);
    line.strip_prefix(key)?.strip_prefix('=')
}

fn unquote(raw: &str) -> String {
    let raw = raw.trim();
    if let Some(inner) = raw.strip_prefix('"').and_then(|r| r.strip_suffix('"')) {
        let mut out = String::with_capacity(inner.len());
        let mut chars = inner.chars();
        while let Some(c) = chars.next() {
            if c == '\\' {
                if let Some(next) = chars.next() {
                    out.push(next);
                }
            } else {
                out.push(c);
            }
        }
        out
    } else if let Some(inner) = raw.strip_prefix('\'').and_then(|r| r.strip_suffix('\'')) {
        inner.to_owned()
    } else {
        // Unquoted: drop a trailing comment.
        raw.split(" #").next().unwrap_or(raw).trim().to_owned()
    }
}

fn expand_home(value: &str, home: &Path) -> String {
    let home = home.to_string_lossy();
    let value = value.replace("${HOME}", &home).replace("$HOME", &home);
    match value.strip_prefix("~/") {
        Some(rest) => format!("{home}/{rest}"),
        None => value,
    }
}

/// Escapes for a double-quoted shell string: the value is taken literally.
fn escape(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for c in value.chars() {
        if matches!(c, '"' | '\\' | '$' | '`') {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(text: &str) -> EnvFile {
        EnvFile {
            lines: text.lines().map(str::to_owned).collect(),
        }
    }

    #[test]
    fn reads_quoted_values_and_expands_home() {
        let env = file("# PROTONPATH=\"/old\"\nPROTONPATH=\"$HOME/.steam/Proton GE\"\n");
        let home = Path::new("/home/u");
        assert_eq!(
            env.get("PROTONPATH", home).as_deref(),
            Some("/home/u/.steam/Proton GE")
        );
        assert_eq!(env.get("LARP_GAME_EXE", home), None);
    }

    #[test]
    fn set_uncomments_in_place_and_keeps_other_lines() {
        let mut env = file("# a comment\n# LARP_GAME_EXE=\"/path\"\nLARP_REFLEX=\"on\"");
        env.set("LARP_GAME_EXE", "/games/x.exe");
        assert_eq!(
            env.lines,
            [
                "# a comment",
                "LARP_GAME_EXE=\"/games/x.exe\"",
                "LARP_REFLEX=\"on\""
            ]
        );
    }

    #[test]
    fn set_escapes_shell_characters() {
        let mut env = file("");
        env.set("K", "a\"b$c");
        assert_eq!(env.lines, ["K=\"a\\\"b\\$c\""]);
        assert_eq!(env.get("K", Path::new("/h")).as_deref(), Some("a\"b$c"));
    }

    #[test]
    fn unset_comments_out() {
        let mut env = file("PROTONPATH=\"/p\"");
        env.unset("PROTONPATH");
        assert_eq!(env.lines, ["# PROTONPATH=\"/p\""]);
        assert_eq!(env.get("PROTONPATH", Path::new("/h")), None);
    }
}
