//! The binary run as a process: the diagram in, the SVG out, and the exit codes. The exit code is 1
//! for a diagram or configuration that does not render, and 2 for a command line that does not parse.

use std::fs;
use std::io::{ErrorKind, Write};
use std::path::PathBuf;
use std::process::{Command, Output, Stdio};

const PIE: &str = "pie title Pets\n  \"Dogs\" : 386\n  \"Cats\" : 85\n";

#[test]
fn warns_about_what_a_diagram_sets_without_an_effect() {
    let output = run(&[], "flowchart LR\n  A --> B\n  click A callback\n");
    assert!(output.status.success(), "{}", stderr(&output));
    assert!(stdout(&output).starts_with("<svg "));
    assert_eq!(
        stderr(&output),
        "warning: the click callback of \"A\" has no effect: the SVG runs no script\n"
    );
}

#[test]
fn writes_the_drawing_when_nobody_reads_the_warnings() {
    let mut child = Command::new(env!("CARGO_BIN_EXE_ferrigura"))
        .arg("-")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("the binary runs");
    // The reader goes before the diagram comes, so the warning meets a closed pipe.
    drop(child.stderr.take());
    let mut stdin = child.stdin.take().expect("the input is a pipe");
    let text = b"flowchart LR\n  A --> B\n  click A callback\n";
    stdin.write_all(text).expect("the binary reads its input");
    drop(stdin);
    let output = child.wait_with_output().expect("the binary ends");
    assert!(output.status.success(), "{}", output.status);
    assert!(stdout(&output).starts_with("<svg "));
}

#[test]
fn reports_notices_for_the_layout_engines_in_this_build() {
    let output = run(&["--licenses"], "");
    assert!(output.status.success(), "{}", stderr(&output));
    let notice = stdout(&output);
    assert!(notice.contains("ELK Layered (EPL-2.0)"));
    assert!(notice.contains(ferrigura_elk::LICENSE_TEXT));
    assert_eq!(notice.contains("TALA (MPL-2.0)"), cfg!(feature = "tala"));
    #[cfg(feature = "tala")]
    {
        if let Some(revision) = ferrigura_tala::SOURCE_REVISION {
            assert!(notice.contains(&format!("/tree/{revision}/crates/ferrigura-tala")));
        } else {
            assert!(notice.contains("TALA Rust source repository:"));
        }
        assert!(notice.contains(ferrigura_tala::SOURCE_NOTICE));
        assert!(notice.contains(ferrigura_tala::LICENSE_TEXT));
        assert!(notice.contains(ferrigura_tala::GO_LICENSE_TEXT));
        assert!(notice.contains(ferrigura_tala::CSS_COLOR_PARSER_LICENSE_TEXT));
    }
}

#[test]
fn animation_is_optional_and_has_validated_speed_and_order() {
    let text = "flowchart LR\n A --> B\n B --> C\n";
    let animated = run(&["--id", "drawing", "--animate"], text);
    assert!(animated.status.success(), "{}", stderr(&animated));
    assert!(stdout(&animated).contains("data-draw-duration="));
    let explicit = run(
        &[
            "--id",
            "drawing",
            "--animation-speed",
            "1",
            "--animation-order",
            "source",
            "--animate",
        ],
        text,
    );
    assert_eq!(stdout(&animated), stdout(&explicit));
    let fast = run(&["--id", "drawing", "--animation-speed", "2"], text);
    assert!(fast.status.success());
    assert_ne!(stdout(&animated), stdout(&fast));
    assert!(!stdout(&run(&["--id", "drawing"], text)).contains("data-draw-style"));
    for args in [
        vec!["--animation-speed", "0"],
        vec!["--animation-speed", "NaN"],
        vec!["--animation-order", "typo"],
    ] {
        assert_eq!(run(&args, text).status.code(), Some(2));
    }
    let unsupported = run(&["--animate"], "sequenceDiagram\n A->>B: Hi\n");
    assert_eq!(unsupported.status.code(), Some(1));
    assert!(stderr(&unsupported).contains("not supported for this diagram type"));
}

#[test]
fn the_default_draws_roles_and_rejects_unknown_options() {
    let text = "flowchart TD\n A([Start]) --> B{Review}\n B --> C[Done]\n";
    let drawn = run(&["--id", "look"], text);
    assert!(drawn.status.success(), "{}", stderr(&drawn));
    assert!(stdout(&drawn).contains("data-role=\"terminal\""));
    let invalid = run(&["--flowchart-mode", "mermaid"], "");
    assert_eq!(invalid.status.code(), Some(2));
    assert!(stderr(&invalid).contains("unknown option --flowchart-mode"));
}

#[test]
fn explicit_layout_engine_selection_keeps_the_existing_elk_output() {
    let flow = "flowchart LR\n A[Input] --> B[Output]\n";
    let default = run(&["--id", "layout"], flow);
    let elk = run(&["--id", "layout", "--layout-engine", "elk"], flow);
    assert!(default.status.success(), "{}", stderr(&default));
    assert!(elk.status.success(), "{}", stderr(&elk));
    assert_eq!(stdout(&default), stdout(&elk));

    let unknown = run(&["--layout-engine", "other"], flow);
    assert_eq!(unknown.status.code(), Some(2));
    assert!(stdout(&unknown).is_empty());
    assert!(stderr(&unknown).contains("expected elk or tala"));

    let unsupported = run(&["--layout-engine", "tala"], PIE);
    assert_eq!(unsupported.status.code(), Some(1));
    assert!(stdout(&unsupported).is_empty());
    assert!(stderr(&unsupported).contains("TALA"));
}

#[cfg(not(feature = "tala"))]
#[test]
fn tala_selection_requires_a_tala_enabled_build() {
    let output = run(&["--layout-engine", "tala"], "flowchart LR\n A[Input]\n");
    assert_eq!(output.status.code(), Some(1));
    assert!(stdout(&output).is_empty());
    assert!(stderr(&output).contains("tala"));
}

#[cfg(feature = "tala")]
#[test]
fn tala_selection_renders_flowcharts() {
    let flow = "flowchart LR\n A[Input]\n";
    let svg = run(&["--layout-engine", "tala"], flow);
    assert!(svg.status.success(), "{}", stderr(&svg));
    assert!(stdout(&svg).contains("Input"));
    let connected = "flowchart LR\n A{Input?} --> B[Output]\n";
    assert!(run(&["--layout-engine", "elk"], connected).status.success());
    let svg = run(&["--layout-engine", "tala"], connected);
    assert!(svg.status.success(), "{}", stderr(&svg));
    assert!(stdout(&svg).contains("Output"));
}

#[test]
fn a_document_that_names_tala_falls_back_when_tala_declines() {
    // More nodes than TALA lays out: 10,001 ids of three letters stay within `maxTextSize`.
    let letters = || b'a'..=b'z';
    let flow = letters()
        .flat_map(|a| letters().flat_map(move |b| letters().map(move |c| [a, b, c])))
        .filter(|id| id != b"end")
        .take(10_001)
        .fold(String::from("flowchart TB\n"), |mut flow, id| {
            flow.push_str(std::str::from_utf8(&id).unwrap());
            flow.push('\n');
            flow
        });
    let named = |layout: &str| format!("---\nconfig:\n  layout: {layout}\n---\n{flow}");
    let tala = named("tala");
    let document = run(&["--id", "document"], &tala);
    assert!(document.status.success(), "{}", stderr(&document));
    // A build with TALA tried it; one without says that it is missing.
    let missing = "warning: the layout \"tala\" is not available: ferrigura uses another one\n";
    let expected = if cfg!(feature = "tala") { "" } else { missing };
    assert_eq!(stderr(&document), expected);
    let elk = run(&["--id", "document"], &named("elk"));
    assert_eq!(stdout(&document), stdout(&elk));
    if cfg!(feature = "tala") {
        // The render call's request keeps its error.
        let requested = run(&["--id", "document", "--layout-engine", "tala"], &tala);
        assert!(!requested.status.success());
        assert!(stderr(&requested).contains("TALA input exceeds its work limit"));
    }
}

#[test]
fn a_document_that_names_a_layout_selects_its_engine() {
    let flow = "flowchart LR\n  Plan --> Code --> Build --> Test --> Ship --> Watch\n  Test --> Plan\n  Watch --> Plan\n";
    let named = |layout: &str| format!("---\nconfig:\n  layout: {layout}\n---\n{flow}");
    let draw = |text: &str, engine: Option<&str>| {
        let mut args = vec!["--id", "document"];
        if let Some(engine) = engine {
            args.extend(["--layout-engine", engine]);
        }
        let output = run(&args, text);
        assert!(output.status.success(), "{}", stderr(&output));
        stdout(&output)
    };
    let tala = named("tala");
    let elk = draw(&tala, Some("elk"));
    // The render call's engine takes precedence over the document.
    assert_eq!(draw(&named("elk"), None), elk);
    if cfg!(feature = "tala") {
        assert_eq!(draw(&tala, None), draw(&tala, Some("tala")));
        assert_ne!(draw(&tala, None), elk);
    } else {
        // A build without TALA lays the document out with ELK.
        assert_eq!(draw(&tala, None), elk);
    }
}

#[cfg(feature = "tala")]
#[test]
fn optimized_tala_cli_can_route_a_labeled_self_loop() {
    let config = scratch("tala-self-loop.json", r#"{"htmlLabels":false}"#);
    let source = "flowchart TB\n  Queue[Retry queue] -->|retry job| Queue\n";
    let svg = run(
        &[
            "--config",
            config.to_str().unwrap(),
            "--layout-engine",
            "tala",
        ],
        source,
    );
    assert!(svg.status.success(), "{}: {}", svg.status, stderr(&svg));
    let svg = stdout(&svg);
    assert!(svg.contains(">retry</tspan>") && svg.contains("job</tspan>"));
}

#[test]
fn argument_errors_are_captured_when_stdin_closes_early() {
    // Larger than a pipe buffer: the rejected command cannot consume this before exiting.
    let input = "x".repeat(8 * 1024 * 1024);
    let output = run(&["--not-an-option"], &input);
    assert_eq!(output.status.code(), Some(2));
    assert!(stdout(&output).is_empty());
    assert!(stderr(&output).contains("unknown option --not-an-option"));
}

fn run(args: &[&str], input: &str) -> Output {
    run_command(
        &mut Command::new(env!("CARGO_BIN_EXE_ferrigura")),
        args,
        input,
    )
}

fn offline() -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_ferrigura"));
    command
        .env_remove("FERRIGURA_FONT_DIR")
        .env("FERRIGURA_OFFLINE", "1")
        .env(
            "FERRIGURA_FONT_CACHE",
            PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("empty-default-font-cache"),
        );
    command
}

fn run_command(command: &mut Command, args: &[&str], input: &str) -> Output {
    let mut child = command
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("the binary starts");
    let write_result = child
        .stdin
        .take()
        .expect("standard input is piped")
        .write_all(input.as_bytes());
    if let Err(error) = write_result {
        // Usage errors can close stdin before it is written; callers still check the child result.
        assert_eq!(
            error.kind(),
            ErrorKind::BrokenPipe,
            "the input is written: {error}"
        );
    }
    child.wait_with_output().expect("the binary finishes")
}

/// A file in the directory cargo gives the integration tests, named for the test that writes it.
fn scratch(name: &str, contents: &str) -> PathBuf {
    let path = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(name);
    fs::write(&path, contents).expect("the scratch file is written");
    path
}

fn stdout(output: &Output) -> String {
    String::from_utf8(output.stdout.clone()).expect("the output is UTF-8")
}

fn stderr(output: &Output) -> String {
    String::from_utf8(output.stderr.clone()).expect("the messages are UTF-8")
}

#[test]
fn standard_input_renders_to_standard_output() {
    let output = run(&[], PIE);
    assert!(output.status.success(), "{}", stderr(&output));
    let svg = stdout(&output);
    assert!(svg.starts_with("<svg "), "{svg}");
    assert!(svg.ends_with("</svg>\n"), "{svg}");
    assert!(svg.contains("id=\"ferrigura-"), "the default id is derived");
}

#[test]
fn the_id_option_names_the_diagram() {
    let output = run(&["--id", "pie-one"], PIE);
    assert!(output.status.success(), "{}", stderr(&output));
    assert!(stdout(&output).contains("id=\"pie-one\""));
}

#[test]
fn a_file_is_the_input_and_the_output_option_writes_the_svg() {
    let input = scratch("file-in-file-out.mmd", PIE);
    let output_path = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("file-in-file-out.svg");
    let output = run(
        &[
            input.to_str().expect("UTF-8 path"),
            "-o",
            output_path.to_str().expect("UTF-8 path"),
        ],
        "",
    );
    assert!(output.status.success(), "{}", stderr(&output));
    assert!(
        stdout(&output).is_empty(),
        "nothing goes to standard output"
    );
    let svg = fs::read_to_string(&output_path).expect("the SVG is written");
    assert!(svg.starts_with("<svg "), "{svg}");
}

#[test]
fn the_configuration_file_applies_its_theme_variables() {
    let config = scratch(
        "pie-colour.json",
        r##"{"themeVariables": {"pie1": "#00ff00"}}"##,
    );
    let output = run(
        &[
            "--config",
            config.to_str().expect("UTF-8 path"),
            "--scheme",
            "light",
        ],
        PIE,
    );
    assert!(output.status.success(), "{}", stderr(&output));
    assert!(stdout(&output).contains("--pie1: #00ff00;"));
}

#[test]
fn the_scheme_option_writes_both_sets_for_auto() {
    let output = run(&["--scheme", "auto"], PIE);
    assert!(output.status.success(), "{}", stderr(&output));
    let svg = stdout(&output);
    assert!(svg.contains("svg:root{color-scheme:light dark;}"), "{svg}");
    assert!(svg.contains("light-dark("), "{svg}");
}

#[test]
fn text_that_is_not_a_diagram_is_an_error_of_the_diagram() {
    let output = run(&[], "not a diagram\n");
    assert_eq!(output.status.code(), Some(1));
    assert!(
        stderr(&output).contains("no diagram type detected"),
        "{}",
        stderr(&output)
    );
}

#[test]
fn a_type_ferrigura_does_not_draw_is_an_error_of_the_diagram_that_names_it() {
    let drawn = "it draws flowchart, state, class, ER, mindmap, sequence, gantt, JSON, YAML, \
                 XY chart, pie and quadrant chart diagrams";
    for (text, name) in [
        ("sankey-beta\n  a,b,8\n", "sankey"),
        ("gitGraph\n  commit\n", "Git graph"),
        ("C4Context\n  title T\n", "C4"),
        ("journey\n  title T\n", "user journey"),
        ("kanban\n  Todo\n", "kanban"),
        ("timeline\n  2020 : a\n", "timeline"),
        ("block-beta\n  A\n", "block"),
        (
            "architecture-beta\n  service a(server)[A]\n",
            "architecture",
        ),
        ("requirementDiagram\n", "requirement"),
        ("info\n", "info"),
    ] {
        let output = run(&[], text);
        assert_eq!(output.status.code(), Some(1), "{text:?}");
        assert!(stdout(&output).is_empty(), "{text:?}");
        assert_eq!(
            stderr(&output),
            format!("ferrigura: ferrigura does not draw {name} diagrams; {drawn}\n"),
            "{text:?}"
        );
    }
}

#[test]
fn a_configuration_that_is_not_an_object_is_refused() {
    let config = scratch("config-array.json", "[1, 2]");
    let output = run(&["--config", config.to_str().expect("UTF-8 path")], PIE);
    assert_eq!(output.status.code(), Some(1));
    assert!(
        stderr(&output).contains("must be a JSON object"),
        "{}",
        stderr(&output)
    );
}

#[test]
fn a_missing_input_file_is_an_error_of_the_diagram() {
    let output = run(&["/nonexistent/ferrigura-missing.mmd"], "");
    assert_eq!(output.status.code(), Some(1));
    assert!(
        stderr(&output).contains("cannot read"),
        "{}",
        stderr(&output)
    );
}

#[test]
fn an_unknown_option_is_a_usage_error() {
    let output = run(&["--bogus"], "");
    assert_eq!(output.status.code(), Some(2));
    assert!(
        stderr(&output).contains("unknown option --bogus"),
        "{}",
        stderr(&output)
    );
    assert!(stderr(&output).contains("--help"));
}

#[test]
fn an_unknown_color_scheme_is_a_usage_error() {
    let output = run(&["--scheme", "blue"], PIE);
    assert_eq!(output.status.code(), Some(2));
}

#[cfg(unix)]
#[test]
fn non_utf8_arguments_are_usage_errors() {
    use std::os::unix::ffi::OsStrExt;

    let output = Command::new(env!("CARGO_BIN_EXE_ferrigura"))
        .arg(std::ffi::OsStr::from_bytes(b"\xff.mmd"))
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2), "{}", stderr(&output));
    assert!(stderr(&output).contains("UTF-8"));
    assert!(output.stdout.is_empty());
}

#[test]
fn info_commands_report_a_closed_pipe_as_an_output_error() {
    for args in [
        &["--help"][..],
        &["-V"],
        &["--licenses"],
        &["fonts", "fetch", "--help"],
    ] {
        let (reader, writer) = std::io::pipe().unwrap();
        drop(reader);
        let output = Command::new(env!("CARGO_BIN_EXE_ferrigura"))
            .args(args)
            .stdout(writer)
            .output()
            .unwrap();
        assert_eq!(
            output.status.code(),
            Some(1),
            "{args:?}: {}",
            stderr(&output)
        );
        assert!(stderr(&output).contains("cannot write standard output"));
    }
}

#[test]
fn help_and_version_print_and_succeed() {
    let help = run(&["--help"], "");
    assert!(help.status.success());
    assert!(stdout(&help).contains("Usage: ferrigura [OPTIONS] [FILE]"));
    assert!(stdout(&help).contains("--no-embed-fonts"));

    let version = run(&["--version"], "");
    assert!(version.status.success());
    assert!(
        stdout(&version).starts_with("ferrigura "),
        "{}",
        stdout(&version)
    );
}

#[test]
fn several_files_render_through_one_renderer_to_standard_output_in_order() {
    let first = scratch("several-first.mmd", PIE);
    let second = scratch("several-second.mmd", "pie title Sports\n  \"Bandy\" : 40\n");
    let single = |path: &PathBuf| {
        let output = run(&[path.to_str().expect("a UTF-8 path")], "");
        assert!(output.status.success(), "{}", stderr(&output));
        stdout(&output)
    };
    let output = run(
        &[
            first.to_str().expect("a UTF-8 path"),
            second.to_str().expect("a UTF-8 path"),
        ],
        "",
    );
    assert!(output.status.success(), "{}", stderr(&output));
    assert_eq!(
        stdout(&output),
        format!("{}{}", single(&first), single(&second))
    );
}

#[test]
fn output_dir_writes_each_svg_named_after_its_input() {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("output-dir");
    let input = scratch("output-dir-pets.mmd", PIE);
    let path = input.to_str().expect("a UTF-8 path");
    let output = run(
        &["--output-dir", dir.to_str().expect("a UTF-8 path"), path],
        "",
    );
    assert!(output.status.success(), "{}", stderr(&output));
    let written = fs::read_to_string(dir.join("output-dir-pets.svg")).expect("the SVG is written");
    let printed = stdout(&run(&[path], ""));
    assert_eq!(written, printed);
}

#[test]
fn output_takes_one_input_and_output_dir_takes_files() {
    let input = scratch("output-two.mmd", PIE);
    let path = input.to_str().expect("a UTF-8 path");
    let output = run(&["-o", "unused.svg", path, path], "");
    assert_eq!(output.status.code(), Some(2));
    assert!(
        stderr(&output).contains("--output takes one input"),
        "{}",
        stderr(&output)
    );
    let output = run(&["--output-dir", "unused", "-"], PIE);
    assert_eq!(output.status.code(), Some(2));
}

#[test]
fn sequence_participants_use_ferrigura_geometry() {
    let sequence = "sequenceDiagram\n participant App\n participant API\n App->>API: Request\n";
    let drawn = run(&["--id", "mode"], sequence);
    assert!(drawn.status.success(), "{}", stderr(&drawn));
    assert!(stdout(&drawn).contains("height=\"56\" name=\"App\""));
}

fn font_file(name: &str) -> String {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../ferrigura-text/tests/fixtures/defaults/fonts")
        .join(name)
        .to_str()
        .expect("UTF-8 fixture path")
        .to_owned()
}

#[test]
fn default_fonts_are_only_required_for_renders_without_explicit_faces() {
    for args in [
        &["--help"][..],
        &["--version"],
        &["--licenses"],
        &["fonts", "fetch", "--help"],
    ] {
        let output = run_command(&mut offline(), args, "");
        assert!(output.status.success(), "{args:?}: {}", stderr(&output));
    }
    let missing = run_command(&mut offline(), &["--no-embed-fonts"], PIE);
    assert_eq!(missing.status.code(), Some(1));
    assert!(
        stderr(&missing).to_ascii_lowercase().contains("offline"),
        "{}",
        stderr(&missing)
    );
    assert!(stdout(&missing).is_empty());
    let file = font_file("FerriguraSans-Variable.ttf");
    let explicit = run_command(&mut offline(), &["--font", &format!("Fixture={file}")], PIE);
    assert!(explicit.status.success(), "{}", stderr(&explicit));
    let local = run_command(
        offline().env(
            "FERRIGURA_FONT_DIR",
            std::path::Path::new(&file).parent().unwrap(),
        ),
        &[],
        PIE,
    );
    assert!(local.status.success(), "{}", stderr(&local));
    assert!(stdout(&local).contains("data:font/"));
}

#[test]
fn a_tampered_default_font_cache_fails_before_output() {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("damaged-default-font-cache");
    fs::create_dir_all(&dir).unwrap();
    let file = dir.join(format!("{}.json", ferrigura::default_fonts::SHA256));
    fs::write(&file, b"tampered").unwrap();
    let output = run_command(offline().env("FERRIGURA_FONT_CACHE", dir), &[], PIE);
    assert_eq!(output.status.code(), Some(1));
    assert!(stderr(&output).contains("integrity"), "{}", stderr(&output));
    assert!(stdout(&output).is_empty());
    assert_eq!(fs::read(&file).unwrap(), b"tampered");
}

#[test]
fn named_font_files_change_layout_and_embed_the_registered_face() {
    let input = "flowchart LR\n A[Wide WWW narrow iii]\n";
    let font = format!(
        "Project Mono={}",
        font_file("AtkinsonHyperlegibleMono-Regular.ttf")
    );
    let custom = run(&["--font", &font, "--id", "fonts"], input);
    assert!(custom.status.success(), "{}", stderr(&custom));
    let ordinary = run(&["--id", "fonts"], input);
    assert!(
        stdout(&custom) != stdout(&ordinary),
        "custom output must differ from the default fonts"
    );
    let custom_svg = stdout(&custom);
    let ordinary_svg = stdout(&ordinary);
    let view_box = |svg: &str| {
        svg.split("viewBox=\"")
            .nth(1)
            .unwrap()
            .split('"')
            .next()
            .unwrap()
            .to_owned()
    };
    assert_ne!(
        view_box(&custom_svg),
        view_box(&ordinary_svg),
        "the registered face must drive layout"
    );
    assert!(
        stdout(&custom).contains("data:font/"),
        "custom font must be embedded"
    );
    for (args, embedded) in [
        (vec!["--no-embed-fonts"], &ordinary_svg),
        (vec!["--no-embed-fonts", "--font", &font], &custom_svg),
    ] {
        let external = run(&args, input);
        assert!(external.status.success(), "{}", stderr(&external));
        let svg = stdout(&external);
        assert!(!svg.contains("data:font/"));
        assert!(!svg.contains("@font-face"));
        assert!(svg.contains(">Wide</tspan>"));
        assert_eq!(view_box(&svg), view_box(embedded));
    }
    let source = "Project Mono:400:normal=https://example.org/mono.woff2";
    let linked = run(
        &["--font", &font, "--no-embed-fonts", "--font-source", source],
        input,
    );
    assert!(linked.status.success(), "{}", stderr(&linked));
    let linked = stdout(&linked);
    assert!(linked.contains("@font-face") && !linked.contains("data:font/"));
    assert_eq!(view_box(&linked), view_box(&custom_svg));
    assert!(!run(&["--font-source", source], input).status.success());
    let explicit = format!(
        "Project Mono:400:normal={}",
        font_file("AtkinsonHyperlegibleMono-Regular.ttf")
    );
    assert_eq!(
        stdout(&custom),
        stdout(&run(&["--font-face", &explicit, "--id", "fonts"], input))
    );
    let numeric = format!(
        "Project Mono:600:italic={}",
        font_file("AtkinsonHyperlegibleMono-Regular.ttf")
    );
    let numeric = run(&["--font-face", &numeric], input);
    assert!(numeric.status.success(), "{}", stderr(&numeric));
}

#[test]
fn registered_fallback_can_draw_an_entire_label() {
    let primary = format!("Primary={}", font_file("FerriguraSans-Variable.ttf"));
    let fallback = format!("Arrows={}", font_file("NotoSansMath-Regular-Arrows.ttf"));
    let output = run(
        &[
            "--font",
            &primary,
            "--font",
            &fallback,
            "--font-fallback",
            "Arrows",
        ],
        "flowchart LR\n A[\"↨\"]\n",
    );
    assert!(output.status.success(), "{}", stderr(&output));
    assert!(stdout(&output).contains("↨"));
    assert!(stdout(&output).contains("data:font/"));
}

#[test]
fn invalid_font_arguments_are_usage_errors() {
    for value in [
        "Family=",
        "=font.ttf",
        "Family",
        "Family:0:normal=font.ttf",
        "Family:1001:normal=font.ttf",
        "Family:2.5:normal=font.ttf",
        "Family:400:oblique=font.ttf",
    ] {
        let option = if value.contains(':') {
            "--font-face"
        } else {
            "--font"
        };
        let output = run(&[option, value], "");
        assert_eq!(
            output.status.code(),
            Some(2),
            "{value}: {}",
            stderr(&output)
        );
        assert!(stdout(&output).is_empty());
    }
}

#[test]
fn fallback_flags_without_faces_keep_the_default_fonts() {
    let ordinary = run(&[], PIE);
    let fallback_only = run(&["--font-fallback", "Unregistered"], PIE);
    assert!(ordinary.status.success(), "{}", stderr(&ordinary));
    assert!(fallback_only.status.success(), "{}", stderr(&fallback_only));
    assert_eq!(ordinary.stdout, fallback_only.stdout);
}

#[test]
fn inferred_font_families_may_contain_css_list_punctuation() {
    let path = font_file("FerriguraSans-Variable.ttf");
    for family in ["A, B", "A\"B", "A'B", "A\\B", " A "] {
        let output = run(&["--font", &format!("{family}={path}")], PIE);
        assert!(output.status.success(), "{family:?}: {}", stderr(&output));
        assert!(stdout(&output).contains("data:font/"));
    }
}

#[test]
fn missing_maxp_fails_at_registration() {
    let path = font_file("FerriguraSans-Variable.ttf");
    let mut bytes = fs::read(path).unwrap();
    let count = u16::from_be_bytes(bytes[4..6].try_into().unwrap()) as usize;
    let record = bytes[12..12 + count * 16]
        .as_chunks_mut::<16>()
        .0
        .iter_mut()
        .find(|record| &record[..4] == b"maxp")
        .unwrap();
    record[..4].copy_from_slice(b"maxq");
    let path = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("missing-maxp.ttf");
    fs::write(&path, bytes).unwrap();
    let output = run(&["--font", &format!("Fixture={}", path.display())], PIE);
    assert_eq!(output.status.code(), Some(1));
    assert!(
        stderr(&output).contains("cannot register font"),
        "{}",
        stderr(&output)
    );
    assert!(output.stdout.is_empty());
}

#[test]
fn registration_failure_does_not_touch_output() {
    let output_file = scratch("font-error-existing.svg", "preserved");
    let missing = format!(
        "Project Mono={}",
        output_file.with_extension("missing").display()
    );
    let output = run(
        &[
            "--font",
            &missing,
            "--output",
            output_file.to_str().unwrap(),
        ],
        PIE,
    );
    assert_eq!(output.status.code(), Some(1));
    assert!(stderr(&output).contains("cannot read font"));
    assert_eq!(fs::read_to_string(&output_file).unwrap(), "preserved");
    let corrupt = scratch("font-error-invalid.ttf", "not a font");
    let corrupt = format!("Project Mono={}", corrupt.display());
    let output = run(&["--font", &corrupt], PIE);
    assert_eq!(output.status.code(), Some(1));
    assert!(stderr(&output).to_ascii_lowercase().contains("font"));
    assert!(stdout(&output).is_empty());
}

#[test]
fn diagram_metadata_cannot_register_font_files_or_urls() {
    let primary = format!("Primary={}", font_file("FerriguraSans-Variable.ttf"));
    for path in [
        "diagram-controlled-font.ttf",
        "https://example.invalid/font.ttf",
    ] {
        let directive = serde_json::json!({
            "fontFamily": "Injected",
            "fonts": [{ "family": "Injected", "path": path }]
        });
        let inputs = [
            format!("%%{{init: {directive}}}%%\nflowchart LR\n A[Hello]\n"),
            format!("---\nconfig: {directive}\n---\nflowchart LR\n A[Hello]\n"),
        ];
        for input in inputs {
            let output = run(&["--font", &primary], &input);
            assert_eq!(output.status.code(), Some(1));
            let message = stderr(&output);
            assert!(message.contains("Injected"), "{message}");
            assert!(message.contains("register"), "{message}");
            assert!(!message.contains("cannot read font"), "{message}");
            assert!(stdout(&output).is_empty());
        }
    }
}

#[test]
fn host_limits_are_enforced() {
    let text = "flowchart LR\n A --> B\n B --> C\n";
    for limit in [1, 2, 3] {
        let config = scratch("limits.json", &format!(r#"{{"maxEdges":{limit}}}"#));
        let output = run(&["--config", config.to_str().unwrap()], text);
        assert_eq!(output.status.success(), limit >= 2, "{}", stderr(&output));
    }
    let text = "%% 😀\npie\n\"A\": 1";
    let length = text.encode_utf16().count();
    for limit in [length - 1, length, length + 1] {
        let config = scratch("text-limit.json", &format!(r#"{{"maxTextSize":{limit}}}"#));
        let output = run(&["--config", config.to_str().unwrap()], text);
        assert_eq!(
            output.status.success(),
            limit >= length,
            "{}",
            stderr(&output)
        );
    }
}

#[test]
fn fixed_clock_matches_library_and_validates_milliseconds() {
    let text = "gantt\n dateFormat HH:mm\n section Work\n Task :a, 00:00, 30d\n";
    let args = ["--now", "1705276800000"];
    let first = run(&args, text);
    assert!(first.status.success(), "{}", stderr(&first));
    assert_eq!(stdout(&first), stdout(&run(&args, text)));
    let renderer = ferrigura::Renderer::builder(&ferrigura_model::value::Value::empty_object())
        .with_all()
        .build();
    let expected = renderer
        .render_with(
            text,
            &ferrigura::RenderOptions {
                now: Some(1705276800000),
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(stdout(&first), format!("{expected}\n"));
    assert!(expected.contains("class=\"today\""));
    assert!(expected.contains("2024-01-15"));
    assert_ne!(stdout(&first), stdout(&run(&["--now", "1705276800"], text)));
    for invalid in ["1.5", "NaN", "8640000000000001"] {
        assert_eq!(run(&["--now", invalid], "").status.code(), Some(2));
    }
}

#[test]
fn a_verified_font_lock_renders_and_rejects_changed_bytes() {
    use sha2::{Digest, Sha256};
    let source = font_file("FerriguraSans-Variable.ttf");
    let bytes = fs::read(&source).unwrap();
    let hash: String = Sha256::digest(&bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    let font_path = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("catalog-lock-font.ttf");
    fs::write(&font_path, &bytes).unwrap();
    let document = serde_json::json!({"schemaVersion":1,"families":["Fixture"],"fallbacks":[],"faces":[{"family":"Fixture","weight":400,"style":"normal","sha256":hash,"size":bytes.len(),"path":font_path}]});
    let lock = scratch("catalog-lock.json", &document.to_string());
    let rendered = run_command(
        &mut offline(),
        &["--font-lock", lock.to_str().unwrap()],
        "flowchart LR\n A[Hello]\n",
    );
    assert!(rendered.status.success(), "{}", stderr(&rendered));
    assert!(stdout(&rendered).contains("data:font/"));
    fs::write(&font_path, b"tampered").unwrap();
    let rejected = run(&["--font-lock", lock.to_str().unwrap()], PIE);
    assert_eq!(rejected.status.code(), Some(1));
    assert!(stderr(&rejected).contains("integrity"));
    assert!(stdout(&rejected).is_empty());
}

#[test]
fn protected_catalog_reuses_warm_cache_without_token_or_network() {
    use sha2::{Digest, Sha256};
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("protected-font-cache");
    let store = dir.join("sha256");
    fs::create_dir_all(&store).unwrap();
    let manifest = fs::read(format!(
        "{}/../../node/ferrigura/test/fixtures/catalog-default.json",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap();
    let hash = |data: &[u8]| -> String {
        Sha256::digest(data)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect()
    };
    fs::write(store.join(hash(&manifest)), manifest).unwrap();
    for name in ["Regular", "Italic", "Bold", "BoldItalic"] {
        let bytes = fs::read(font_file(&format!(
            "../../lexica/LexicaUltralegible-{name}.ttf"
        )))
        .unwrap();
        fs::write(store.join(hash(&bytes)), bytes).unwrap();
    }
    let lock = dir.join("font-lock.json");
    for offline in [false, true] {
        let mut command = Command::new(env!("CARGO_BIN_EXE_ferrigura"));
        command.env_remove("FERRIGURA_DOWNLOAD_TOKEN").args([
            "fonts",
            "fetch",
            "--protected",
            "--cache",
            dir.to_str().unwrap(),
            "--lock",
            lock.to_str().unwrap(),
            "Lexica Ultralegible",
        ]);
        if offline {
            command.arg("--offline");
        }
        let output = command.output().unwrap();
        assert!(output.status.success(), "{}", stderr(&output));
    }
    let cold = dir.join("cold");
    let output = Command::new(env!("CARGO_BIN_EXE_ferrigura"))
        .env_remove("FERRIGURA_DOWNLOAD_TOKEN")
        .args([
            "fonts",
            "fetch",
            "--protected",
            "--cache",
            cold.to_str().unwrap(),
            "Lexica Ultralegible",
        ])
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(stderr(&output).contains("FERRIGURA_DOWNLOAD_TOKEN"));
    assert!(!cold.exists());
    let output = Command::new(env!("CARGO_BIN_EXE_ferrigura"))
        .env_remove("FERRIGURA_DOWNLOAD_TOKEN")
        .args([
            "fonts",
            "fetch",
            "--protected",
            "--offline",
            "--cache",
            cold.to_str().unwrap(),
            "Lexica Ultralegible",
        ])
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(stderr(&output).contains("offline cache misses"));
    assert!(!cold.exists());
    let mut custom = Command::new(env!("CARGO_BIN_EXE_ferrigura"));
    let output = custom
        .env("FERRIGURA_DOWNLOAD_TOKEN", "do-not-log-this")
        .args([
            "fonts",
            "fetch",
            "--protected",
            "--base",
            "https://mirror.invalid/",
            "Lexica Ultralegible",
        ])
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(!stderr(&output).contains("do-not-log-this"));
    assert!(stderr(&output).contains("custom catalog"));
    let output = Command::new(env!("CARGO_BIN_EXE_ferrigura"))
        .env("FERRIGURA_DOWNLOAD_TOKEN", "do-not-log-this")
        .args([
            "fonts",
            "fetch",
            "--protected",
            "--manifest",
            "https://mirror.invalid/catalog.json",
            "--sha256",
            &"0".repeat(64),
            "Lexica Ultralegible",
        ])
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(stderr(&output).contains("custom catalog"));
    assert!(!stderr(&output).contains("do-not-log-this"));
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn double_dash_renders_files_starting_with_a_dash() {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("dash-filenames");
    fs::create_dir_all(&dir).unwrap();
    let dash_file = dir.join("-diagram.mmd");
    fs::write(&dash_file, PIE).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_ferrigura"))
        .current_dir(&dir)
        .args(["--id", "dashed", "--", "-diagram.mmd"])
        .output()
        .expect("the binary runs");
    assert!(output.status.success(), "{}", stderr(&output));
    assert!(stdout(&output).contains("id=\"dashed\""));
    fs::remove_dir_all(dir).unwrap();
}

#[cfg(any(target_os = "macos", target_os = "windows"))]
#[test]
fn output_dir_rejects_case_only_filename_collisions() {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("case-collision-out");
    let output = run(
        &[
            "--output-dir",
            dir.to_str().unwrap(),
            "first/Diagram.mmd",
            "second/diagram.mmd",
        ],
        "",
    );
    assert_eq!(output.status.code(), Some(2));
    assert!(stderr(&output).contains("collides with"));
    assert!(!dir.exists());
}

#[cfg(target_os = "macos")]
#[test]
fn output_dir_rejects_unicode_normalization_collisions_on_macos() {
    let root = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("apfs-norm-collision");
    let first_dir = root.join("nfc");
    let second_dir = root.join("nfd");
    let out_dir = root.join("out");
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&first_dir).unwrap();
    fs::create_dir_all(&second_dir).unwrap();
    let nfc = first_dir.join("Caf\u{00e9}.mmd");
    let nfd = second_dir.join("Cafe\u{0301}.mmd");
    fs::write(&nfc, "pie\n  \"First\" : 1\n").unwrap();
    fs::write(&nfd, "pie\n  \"Second\" : 1\n").unwrap();
    let output = run(
        &[
            "--output-dir",
            out_dir.to_str().unwrap(),
            nfc.to_str().unwrap(),
            nfd.to_str().unwrap(),
        ],
        "",
    );
    assert_eq!(output.status.code(), Some(1), "{}", stderr(&output));
    assert!(
        stderr(&output).contains("collides with"),
        "{}",
        stderr(&output)
    );
    // First SVG was preserved, not silently overwritten by the second input.
    let written = fs::read_to_string(out_dir.join("Caf\u{00e9}.svg")).unwrap();
    assert!(written.contains("First"));
    assert!(!written.contains("Second"));
    fs::remove_dir_all(root).unwrap();
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
#[test]
fn output_dir_allows_case_distinct_filenames_on_case_sensitive_platforms() {
    let root = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("case-sensitive-out");
    let first_dir = root.join("first");
    let second_dir = root.join("second");
    let out_dir = root.join("out");
    fs::create_dir_all(&first_dir).unwrap();
    fs::create_dir_all(&second_dir).unwrap();
    let upper = first_dir.join("Diagram.mmd");
    let lower = second_dir.join("diagram.mmd");
    fs::write(&upper, PIE).unwrap();
    fs::write(&lower, PIE).unwrap();
    let output = run(
        &[
            "--output-dir",
            out_dir.to_str().unwrap(),
            upper.to_str().unwrap(),
            lower.to_str().unwrap(),
        ],
        "",
    );
    assert!(output.status.success(), "{}", stderr(&output));
    assert!(out_dir.join("Diagram.svg").is_file());
    assert!(out_dir.join("diagram.svg").is_file());
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn bounded_reads_reject_oversized_inputs_and_configs_while_allowing_custom_max_text_size() {
    let oversized_input = "a".repeat(200_000);
    let output = run(&[], &oversized_input);
    assert_eq!(output.status.code(), Some(1));
    assert!(
        stderr(&output).contains("exceeds size limit"),
        "{}",
        stderr(&output)
    );

    // A diagram larger than the default 50,000 UTF-16 limit succeeds when maxTextSize is raised.
    let comment_pad = " ".repeat(60_000);
    let large_valid = format!("%%{comment_pad}\n{PIE}");
    let config = scratch("large-text-limit.json", r#"{"maxTextSize": 100000}"#);
    let raised = run(&["--config", config.to_str().unwrap()], &large_valid);
    assert!(raised.status.success(), "{}", stderr(&raised));
    assert!(stdout(&raised).starts_with("<svg "));

    // Oversized config file is rejected without reading past the 2 MiB ceiling.
    let huge_config = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("oversized-config.json");
    let file = fs::File::create(&huge_config).unwrap();
    file.set_len(2 * 1024 * 1024 + 1).unwrap();
    let config_err = run(&["--config", huge_config.to_str().unwrap()], PIE);
    assert_eq!(config_err.status.code(), Some(1));
    assert!(
        stderr(&config_err).contains("exceeds size limit"),
        "{}",
        stderr(&config_err)
    );
    fs::remove_file(huge_config).unwrap();
}
