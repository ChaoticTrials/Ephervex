//! The text an instance contributes to a bug report: the versions it runs and
//! how to reproduce the bug.
//!
//! It is Markdown meant to be pasted into an issue, built from local data
//! alone. It carries no instance name, path or other detail from the user's
//! machine beyond what the user wrote in the case.

use std::fmt::Write as _;

use ephervex_model::InstanceId;

use crate::{App, CaseStep, CoreResult, InstalledHost, ManagedModEntry, validated_issue_link};

impl App {
    /// The summary of an instance, ready to paste into an issue.
    pub fn issue_summary(&self, instance: InstanceId) -> CoreResult<String> {
        let record = self.current_client(instance)?;
        let mods = self
            .host_mod_snapshot(InstalledHost::Instance(instance))?
            .mods;
        let case = self.organization()?.case_of(instance);
        // A hand-edited link that would be refused today, such as one carrying
        // credentials, is not passed on.
        let issue_link = record
            .issue_link
            .as_deref()
            .and_then(|link| validated_issue_link(link).ok().flatten());
        Ok(render(
            &record.minecraft_version,
            &record.loader.to_string(),
            &mods,
            &case.steps,
            issue_link.as_deref(),
        ))
    }
}

fn render(
    minecraft: &str,
    loader: &str,
    mods: &[ManagedModEntry],
    steps: &[CaseStep],
    issue_link: Option<&str>,
) -> String {
    let enabled: Vec<&ManagedModEntry> = mods
        .iter()
        .filter(|entry| entry.presence.is_enabled())
        .collect();

    let mut out = String::new();
    let _ = writeln!(out, "## Versions\n");
    let _ = writeln!(out, "- Minecraft: {minecraft}");
    let _ = writeln!(out, "- Loader: {loader}");
    if enabled.is_empty() {
        let _ = writeln!(out, "- Mods: none");
    } else {
        // The blank lines around the list are what make Markdown render it
        // inside the HTML block.
        let _ = writeln!(out, "\n<details>");
        let _ = writeln!(out, "<summary>Mods ({})</summary>\n", enabled.len());
        for entry in enabled {
            let _ = writeln!(out, "- {}", mod_line(entry));
        }
        let _ = writeln!(out, "\n</details>");
    }

    if !steps.is_empty() {
        let _ = writeln!(out, "\n## How to reproduce\n");
        for (index, step) in steps.iter().enumerate() {
            let _ = writeln!(out, "{}. {}", index + 1, step_line(&step.text));
        }
        if let Some(link) = issue_link {
            let _ = writeln!(out, "\nIssue: {link}");
        }
    }
    out.truncate(out.trim_end().len());
    out
}

/// A mod's name and version, or its file name when the version cannot be
/// proven.
fn mod_line(entry: &ManagedModEntry) -> String {
    match entry
        .installed_version()
        .filter(|version| !version.trim().is_empty())
    {
        Some(version) => format!("{} {}", inline(entry.display_name()), inline(version)),
        None => format!("{} (version unknown)", inline(&entry.file_name)),
    }
}

/// A provider's or a file's text as literal Markdown on one line.
fn inline(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut previous = None;
    let mut characters = text.chars().peekable();
    while let Some(character) = characters.next() {
        let markup = match character {
            '\\' | '`' | '*' | '[' | ']' | '<' | '&' | '~' => true,
            // Inside a word, as in a file name, an underscore is literal.
            '_' => {
                !(previous.is_some_and(char::is_alphanumeric)
                    && characters
                        .peek()
                        .copied()
                        .is_some_and(char::is_alphanumeric))
            }
            // These start a heading, quote or list at the head of an item.
            '#' | '>' | '+' | '-' => previous.is_none(),
            _ => false,
        };
        if markup {
            out.push('\\');
        }
        out.push(if character.is_control() {
            ' '
        } else {
            character
        });
        previous = Some(character);
    }
    out
}

/// A step as the user wrote it, except that `<` outside a code span cannot
/// open an HTML tag, which would hide what follows.
fn step_line(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(character) = rest.chars().next() {
        let taken = match character {
            // An escape the user wrote already covers what follows it.
            '\\' => {
                1 + usize::from(
                    rest.chars()
                        .nth(1)
                        .is_some_and(|c| c.is_ascii_punctuation()),
                )
            }
            '`' => code_span_len(rest),
            '<' => {
                out.push('\\');
                1
            }
            _ => character.len_utf8(),
        };
        let (head, tail) = rest.split_at(taken);
        out.push_str(head);
        rest = tail;
    }
    out
}

/// The length of the code span `text` starts with, or of its opening backticks
/// when nothing closes them.
fn code_span_len(text: &str) -> usize {
    let backticks = |from: &str| from.len() - from.trim_start_matches('`').len();
    let open = backticks(text);
    let mut at = open;
    while let Some(found) = text.get(at..).and_then(|rest| rest.find('`')) {
        let start = at + found;
        let run = text.get(start..).map_or(0, backticks);
        if run == open {
            return start + run;
        }
        at = start + run;
    }
    open
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use ephervex_model::{LoaderKind, LoaderSelection};
    use ephervex_storage::{CaseNotes, NewClient, Paths, metadata::client_game_dir};

    use super::*;
    use crate::{
        ModIdentity, ModOrigin, ModPresence, SideRequirement, mod_display_cache::ModDisplay,
    };

    fn entry(file_name: &str, presence: ModPresence) -> ManagedModEntry {
        ManagedModEntry {
            logical_path: format!("mods/{file_name}").into(),
            file_name: file_name.to_owned(),
            origin: ModOrigin::HandPlaced,
            identity: ModIdentity::Unresolved,
            original_identity: None,
            hashes: Vec::new(),
            size: None,
            client: SideRequirement::Unknown,
            server: SideRequirement::Unknown,
            presence,
            details: None,
            cached: None,
            icon: None,
        }
    }

    fn known(file_name: &str, title: &str, version: Option<&str>) -> ManagedModEntry {
        ManagedModEntry {
            cached: Some(ModDisplay {
                title: title.to_owned(),
                version: version.map(str::to_owned),
                author: None,
                game_versions: Vec::new(),
                loaders: Vec::new(),
                icon: None,
            }),
            ..entry(file_name, ModPresence::Installed)
        }
    }

    fn steps(texts: &[&str]) -> Vec<CaseStep> {
        let mut case = CaseNotes::default();
        for text in texts {
            case.add_step(text).expect("step");
        }
        case.set_step_done(1, true);
        case.steps
    }

    #[test]
    fn the_summary_has_versions_with_the_mods_and_the_steps_to_reproduce() {
        let mods = [
            known("create.jar", "Create", Some("0.5.1")),
            entry("hand-made.jar", ModPresence::Installed),
            known("untitled.jar", "Titled Without Version", None),
            entry("off.jar", ModPresence::Disabled),
            entry("gone.jar", ModPresence::Missing),
        ];

        assert_eq!(
            render(
                "1.20.1",
                "Forge 47.3.0",
                &mods,
                &steps(&["Place a belt", "Fill it"]),
                Some("https://example.com/issues/7"),
            ),
            "## Versions\n\n\
             - Minecraft: 1.20.1\n- Loader: Forge 47.3.0\n\n\
             <details>\n<summary>Mods (3)</summary>\n\n\
             - Create 0.5.1\n\
             - hand-made.jar (version unknown)\n\
             - untitled.jar (version unknown)\n\n\
             </details>\n\n\
             ## How to reproduce\n\n\
             1. Place a belt\n2. Fill it\n\n\
             Issue: https://example.com/issues/7"
        );
    }

    #[test]
    fn without_steps_there_is_no_reproduce_section_and_no_link() {
        assert_eq!(
            render(
                "1.21.1",
                "Vanilla",
                &[],
                &[],
                Some("https://example.com/issues/7")
            ),
            "## Versions\n\n- Minecraft: 1.21.1\n- Loader: Vanilla\n- Mods: none"
        );
    }

    #[test]
    fn a_mod_title_cannot_break_out_of_the_collapsed_list() {
        let mods = [known("x.jar", "</details>\nOdd", Some("1"))];
        let text = render("1.20.1", "Vanilla", &mods, &[], None);
        assert!(text.contains("- \\</details> Odd 1\n"), "{text}");
    }

    #[test]
    fn a_mods_name_reads_as_literal_text() {
        for (name, written) in [
            (r"\</details>", r"\\\</details>"),
            (
                "![x](https://example.com/p.png)",
                r"!\[x\](https://example.com/p.png)",
            ),
            ("*a* `b` _c_ & ~d~", r"\*a\* \`b\` \_c\_ \& \~d\~"),
            ("# Head", r"\# Head"),
            ("foo_bar-1.2+mc1.20.jar", "foo_bar-1.2+mc1.20.jar"),
        ] {
            assert_eq!(inline(name), written, "{name}");
        }
    }

    #[test]
    fn a_step_keeps_its_angle_brackets_and_its_code() {
        for (step, written) in [
            ("Run /give <player> chest", r"Run /give \<player> chest"),
            ("Type `<tag>` then <!--", r"Type `<tag>` then \<!--"),
            ("``a ` <b>`` <c>", r"``a ` <b>`` \<c>"),
            ("An open ` <d>", r"An open ` \<d>"),
            (r"Already \<e> and \` <f>", r"Already \<e> and \` \<f>"),
        ] {
            assert_eq!(step_line(step), written, "{step}");
        }
    }

    #[test]
    fn an_instance_summary_is_read_from_its_files_and_case() {
        let base = tempfile::tempdir().expect("temp dir");
        let app = App::open_at(Paths::rooted_at(base.path())).expect("open");
        let record = app
            .create_client_for_test(NewClient::new(
                "Conveyor dupe",
                "1.21.1",
                LoaderSelection::exact(LoaderKind::NeoForge, "21.1.250"),
            ))
            .expect("create");
        let mods = client_game_dir(&record.root).join("mods");
        std::fs::create_dir_all(&mods).expect("mods dir");
        for name in ["on.jar", "off.jar.disabled"] {
            std::fs::write(mods.join(name), b"jar").expect("jar");
        }
        app.add_case_step(record.id, "Join a world").expect("step");
        let mut stored = app.current_client(record.id).expect("record");
        stored.issue_link = Some("https://user:token@example.com/7".to_owned());
        ephervex_storage::metadata::write_client_metadata(&stored.root, &stored)
            .expect("hand edit");

        assert_eq!(
            app.issue_summary(record.id).expect("summary"),
            "## Versions\n\n\
             - Minecraft: 1.21.1\n- Loader: NeoForge 21.1.250\n\n\
             <details>\n<summary>Mods (1)</summary>\n\n\
             - on.jar (version unknown)\n\n\
             </details>\n\n\
             ## How to reproduce\n\n1. Join a world"
        );
    }
}
