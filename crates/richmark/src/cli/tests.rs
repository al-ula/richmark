use super::{
    AppearanceOption, CliArgs, LaunchFileTarget, SidebarOption, SourceLocation, ViewMode,
    parse_path_and_location, resolve_launch_config,
};
use clap::Parser as _;
use std::fs;
use std::path::{Path, PathBuf};

#[test]
fn parses_path_with_line_and_column_and_preserves_existing_colon_filenames() {
    assert_eq!(
        parse_path_and_location("notes.md:12", |_| false),
        (
            PathBuf::from("notes.md"),
            Some(SourceLocation {
                line: 12,
                column: None,
            })
        )
    );
    assert_eq!(
        parse_path_and_location("notes.md:12:5", |_| false),
        (
            PathBuf::from("notes.md"),
            Some(SourceLocation {
                line: 12,
                column: Some(5),
            })
        )
    );
    assert_eq!(
        parse_path_and_location("C:\\docs\\notes.md:7:3", |_| false),
        (
            PathBuf::from("C:\\docs\\notes.md"),
            Some(SourceLocation {
                line: 7,
                column: Some(3),
            })
        )
    );
    assert_eq!(
        parse_path_and_location("notes:2026.md", |path| path == Path::new("notes:2026.md")),
        (PathBuf::from("notes:2026.md"), None)
    );
    assert_eq!(
        parse_path_and_location("notes.md:0", |_| false),
        (PathBuf::from("notes.md:0"), None)
    );
}

#[test]
fn resolves_utf8_and_crlf_line_and_column_offsets() {
    let text = "first\r\ncafé line\nthird";
    assert_eq!(
        SourceLocation {
            line: 1,
            column: Some(1),
        }
        .resolve_byte_offset(text),
        0
    );
    assert_eq!(
        SourceLocation {
            line: 2,
            column: None,
        }
        .resolve_byte_offset(text),
        7
    );
    // "café" is 5 bytes ('c','a','f', 2-byte 'é'), so column 5 is the space after 'é'.
    assert_eq!(
        SourceLocation {
            line: 2,
            column: Some(5),
        }
        .resolve_byte_offset(text),
        12
    );
    // Out-of-bounds line clamps to end of buffer; out-of-bounds column clamps to line end.
    assert_eq!(
        SourceLocation {
            line: 1,
            column: Some(99),
        }
        .resolve_byte_offset(text),
        5
    );
    assert_eq!(
        SourceLocation {
            line: 99,
            column: Some(1),
        }
        .resolve_byte_offset(text),
        text.len()
    );
}

#[test]
fn resolves_flags_directory_existing_and_new_files() -> Result<(), Box<dyn std::error::Error>> {
    let temp = tempfile::tempdir()?;
    let docs_dir = temp.path().join("docs");
    fs::create_dir(&docs_dir)?;
    let existing = docs_dir.join("readme.md");
    fs::write(&existing, "# Hi\n")?;

    let args = CliArgs::try_parse_from([
        "richmark",
        "--foreground",
        "--read-only",
        "--source",
        "--sidebar",
        "outline",
        "--appearance",
        "dark",
        "--theme",
        "Catppuccin Mocha",
        "docs",
        "docs/readme.md:1:3",
        "docs/new.md",
    ])?;
    assert!(args.foreground);
    assert!(!args.launch_config_stdin);

    let config = resolve_launch_config(args, temp.path(), true, || Ok(String::new()))?;
    assert_eq!(config.directory, Some(docs_dir));
    assert!(config.read_only);
    assert_eq!(config.view_mode, Some(ViewMode::Source));
    assert_eq!(config.sidebar, Some(SidebarOption::Outline));
    assert_eq!(config.appearance, Some(AppearanceOption::Dark));
    assert_eq!(config.theme.as_deref(), Some("Catppuccin Mocha"));
    assert_eq!(
        config.files,
        vec![
            LaunchFileTarget::Existing {
                path: existing,
                location: Some(SourceLocation {
                    line: 1,
                    column: Some(3),
                }),
            },
            LaunchFileTarget::NewFile {
                path: temp.path().join("docs/new.md"),
                location: None,
            },
        ]
    );
    Ok(())
}

#[test]
fn defaults_to_detached_and_accepts_internal_stdin_handoff_flag()
-> Result<(), Box<dyn std::error::Error>> {
    let default_launch = CliArgs::try_parse_from(["richmark", "notes.md"])?;
    assert!(!default_launch.foreground);
    assert!(!default_launch.launch_config_stdin);

    let internal_handoff = CliArgs::try_parse_from(["richmark", "--launch-config-stdin"])?;
    assert!(internal_handoff.launch_config_stdin);

    assert!(CliArgs::try_parse_from(["richmark", "ctl", "--foreground", "list"]).is_err());
    Ok(())
}

#[test]
fn rejects_invalid_directory_and_missing_parent_combinations()
-> Result<(), Box<dyn std::error::Error>> {
    let temp = tempfile::tempdir()?;
    fs::create_dir(temp.path().join("a"))?;
    fs::create_dir(temp.path().join("b"))?;

    let multi_dir = CliArgs::try_parse_from(["richmark", "a", "b"])?;
    assert!(resolve_launch_config(multi_dir, temp.path(), true, || Ok(String::new())).is_err());

    let missing_parent = CliArgs::try_parse_from(["richmark", "missing/file.md"])?;
    assert!(
        resolve_launch_config(missing_parent, temp.path(), true, || Ok(String::new())).is_err()
    );

    assert!(CliArgs::try_parse_from(["richmark", "--source", "--rich"]).is_err());
    Ok(())
}

#[test]
fn handles_explicit_and_piped_stdin() -> Result<(), Box<dyn std::error::Error>> {
    let temp = tempfile::tempdir()?;

    let explicit = CliArgs::try_parse_from(["richmark", "-"])?;
    let config = resolve_launch_config(explicit, temp.path(), true, || Ok("# Stdin".into()))?;
    assert_eq!(
        config.files,
        vec![LaunchFileTarget::Stdin {
            source: "# Stdin".to_owned(),
        }]
    );

    let piped = CliArgs::try_parse_from(["richmark"])?;
    let config = resolve_launch_config(piped, temp.path(), false, || Ok("piped".into()))?;
    assert_eq!(
        config.files,
        vec![LaunchFileTarget::Stdin {
            source: "piped".to_owned(),
        }]
    );

    let empty_non_tty = CliArgs::try_parse_from(["richmark"])?;
    let config = resolve_launch_config(empty_non_tty, temp.path(), false, || Ok(String::new()))?;
    assert!(config.files.is_empty());
    Ok(())
}
