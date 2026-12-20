mod diff;
mod kubectl_plugin;
mod output;
mod parse;
mod patch;
mod policy;
mod value;
mod write;

use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use anyhow::{bail, Context};
use clap::{CommandFactory, Parser};

use output::OutputFormat;
use parse::Format;

/// Semantic diff for structured data files (JSON, YAML, CSV, TOML, XML).
///
/// Compares data by structure instead of line by line: key order and
/// formatting are ignored, arrays of objects can be matched by a key field,
/// and changes are reported as data paths.
#[derive(Parser)]
#[command(name = "datadiff", version, about)]
struct Cli {
    /// Old (baseline) file, or `-` to read from stdin.
    old: Option<PathBuf>,
    /// New file to compare against the baseline, or `-` to read from stdin.
    new: Option<PathBuf>,

    #[command(subcommand)]
    command: Option<Sub>,

    /// Field used to match array elements / CSV rows instead of position
    /// (e.g. --key id). Reordering then counts as "no change".
    #[arg(long, env = "DATADIFF_KEY")]
    key: Option<String>,

    /// File format. Autodetected from the extension by default.
    #[arg(long, value_enum, env = "DATADIFF_FORMAT")]
    format: Option<Format>,

    /// Also print unchanged entries (grey `=` lines).
    #[arg(long, env = "DATADIFF_SHOW_UNCHANGED")]
    show_unchanged: bool,

    /// Disable colored output.
    #[arg(long, env = "DATADIFF_NO_COLOR", global = true)]
    no_color: bool,

    /// Output format: human-readable text or machine-readable JSON.
    #[arg(long, value_enum, env = "DATADIFF_OUTPUT")]
    output: Option<OutputFormat>,

    /// Always exit with code 0 when the comparison succeeds, even when
    /// differences are found (for use as a git external diff driver).
    /// Errors still exit with code 2.
    #[arg(long, env = "DATADIFF_EXIT_ZERO")]
    exit_zero: bool,

    /// Risk policy for CI: exit 1 only when a change path matches one of
    /// these patterns (exact, dot-segment prefix, or `*` glob). Other
    /// changes still print but exit 0. Repeatable, comma-separated.
    #[arg(long, env = "DATADIFF_FAIL_ON", value_delimiter = ',')]
    fail_on: Vec<String>,

    /// Leave out changes whose path matches one of these patterns (same
    /// syntax as --fail-on): they are not printed, counted or checked.
    /// Repeatable, comma-separated.
    #[arg(long, env = "DATADIFF_IGNORE", value_delimiter = ',')]
    ignore: Vec<String>,
}

#[derive(clap::Subcommand)]
enum Sub {
    /// Apply a JSON patch (as produced by `datadiff --output json`) to a
    /// file and print the patched document as JSON to stdout.
    Patch {
        /// File to patch.
        file: PathBuf,
        /// Patch document in the `--output json` format.
        patch: PathBuf,
    },
    /// Diff two versions of a file using git's external-diff calling
    /// convention. Configure with:
    ///   git config diff.datadiff.command "datadiff git-diff"
    GitDiff {
        /// The path as git knows it; the format is taken from this name.
        path: PathBuf,
        /// Old version, staged by git in a temporary file.
        old_file: PathBuf,
        /// Blob hash of the old version (unused).
        old_hex: String,
        /// File mode of the old version (unused).
        old_mode: String,
        /// New version, staged by git in a temporary file.
        new_file: PathBuf,
        /// Blob hash of the new version (unused).
        new_hex: String,
        /// File mode of the new version (unused).
        new_mode: String,
    },
    /// Print a file in canonical form on stdout: keys sorted, formatting
    /// uniform. Configure as git's textconv with:
    ///   git config diff.datadiff.textconv "datadiff normalize"
    Normalize {
        /// File to canonicalize.
        file: PathBuf,
    },
    /// Convert a file between supported formats (e.g. YAML to JSON). The
    /// output format is taken from the output file's extension.
    Convert {
        /// Input file.
        input: PathBuf,
        /// Output file (created or overwritten).
        output: PathBuf,
    },
    /// Print a shell completion script for the given shell to stdout.
    Completions {
        /// Shell to generate the completion script for.
        shell: clap_complete::Shell,
    },
}

fn run_diff(cli: &Cli) -> anyhow::Result<DiffOutcome> {
    let old_path = cli
        .old
        .as_deref()
        .context("missing OLD and NEW file arguments (or use a subcommand like `patch`)")?;
    let new_path = cli.new.as_deref().context("missing NEW file argument")?;
    match (old_path.is_dir(), new_path.is_dir()) {
        (true, true) => diff_dirs(cli, old_path, new_path),
        (false, false) => diff_files(cli, old_path, new_path, None),
        _ => bail!("a directory can only be compared with a directory"),
    }
}

/// Diff two directories file by file, pairing files by name. This is how
/// `kubectl diff` calls `$KUBECTL_EXTERNAL_DIFF`: one file per object in a
/// LIVE and a MERGED directory, named `group.version.Kind.namespace.name`
/// with no format extension, so a name without a known extension is read as
/// YAML, the only format kubectl writes. A file missing on one side, or empty
/// there (kubectl's placeholder for an object not in the cluster yet), is
/// reported entry by entry. Only files that changed are printed, each under
/// its name.
fn diff_dirs(cli: &Cli, old_dir: &Path, new_dir: &Path) -> anyhow::Result<DiffOutcome> {
    if cli.output.is_some_and(|o| o != OutputFormat::Text) {
        // One document per file would not add up to a single valid document.
        bail!("directories can only be compared with --output text");
    }
    let mut names = dir_file_names(old_dir)?;
    names.extend(dir_file_names(new_dir)?);

    let mut total = DiffOutcome {
        summary: diff::Summary::default(),
        fail_on_hit: false,
    };
    for name in &names {
        let side = |dir: &Path| {
            let path = dir.join(name);
            // read_and_parse treats /dev/null as "no document here".
            if path.exists() {
                path
            } else {
                PathBuf::from("/dev/null")
            }
        };
        let format = cli
            .format
            .unwrap_or_else(|| parse::detect_format(Path::new(name)).unwrap_or(Format::Yaml));
        let file_diff = compare(cli, &side(old_dir), &side(new_dir), format)
            .with_context(|| format!("cannot compare '{}'", name.to_string_lossy()))?;
        if file_diff.summary.total() == 0 && !cli.show_unchanged {
            continue;
        }
        println!("{}", Path::new(name).display());
        print_diff(cli, &file_diff);
        let outcome = file_diff.into_outcome(cli);
        total.summary.added += outcome.summary.added;
        total.summary.removed += outcome.summary.removed;
        total.summary.modified += outcome.summary.modified;
        total.fail_on_hit |= outcome.fail_on_hit;
    }
    Ok(total)
}

/// Names of the files directly inside `dir`, sorted. kubectl writes a flat
/// directory, so a nested one is reported rather than silently skipped.
fn dir_file_names(dir: &Path) -> anyhow::Result<std::collections::BTreeSet<std::ffi::OsString>> {
    let mut names = std::collections::BTreeSet::new();
    let entries = std::fs::read_dir(dir)
        .with_context(|| format!("cannot read directory '{}'", dir.display()))?;
    for entry in entries {
        let entry = entry.with_context(|| format!("cannot read directory '{}'", dir.display()))?;
        if entry.path().is_dir() {
            bail!(
                "nested directories are not compared: '{}'",
                entry.path().display()
            );
        }
        names.insert(entry.file_name());
    }
    Ok(names)
}

/// Diff two files. `named_as` is the path the format should be detected from
/// when it differs from the files being read — git stages the two versions in
/// temporary files whose names need not carry the original extension.
fn diff_files(
    cli: &Cli,
    old_path: &Path,
    new_path: &Path,
    named_as: Option<&Path>,
) -> anyhow::Result<DiffOutcome> {
    let old_stdin = is_stdin(old_path);
    let new_stdin = is_stdin(new_path);
    if old_stdin && new_stdin {
        bail!("both sides are '-', but stdin can only be read once");
    }

    let format = match cli.format {
        Some(f) => f,
        None => {
            if old_stdin || new_stdin {
                bail!("cannot detect format of stdin; pass --format");
            }
            named_as
                .map(parse::detect_format)
                .unwrap_or_else(|| Err(anyhow::anyhow!("no name given")))
                .or_else(|_| parse::detect_format(old_path))
                .or_else(|_| parse::detect_format(new_path))
                .context("format autodetection failed for both files")?
        }
    };

    let file_diff = compare(cli, old_path, new_path, format)?;
    print_diff(cli, &file_diff);
    Ok(file_diff.into_outcome(cli))
}

/// The changes between two files, computed but not yet printed.
struct FileDiff {
    changes: Vec<diff::Change>,
    summary: diff::Summary,
    old_value: value::Value,
}

fn compare(
    cli: &Cli,
    old_path: &Path,
    new_path: &Path,
    format: Format,
) -> anyhow::Result<FileDiff> {
    let (old_value, new_value) = if format == Format::Csv {
        read_and_parse_csv_pair(old_path, new_path)?
    } else {
        (
            read_and_parse(old_path, format)?,
            read_and_parse(new_path, format)?,
        )
    };

    // A missing side (git diff driver passes /dev/null for added/deleted
    // files) diffs as an empty container of the other side's type, so an
    // added file reports every entry as `+` instead of one root change.
    let old_value =
        old_value.unwrap_or_else(|| empty_like(new_value.as_ref().unwrap_or(&value::Value::Null)));
    let new_value = new_value.unwrap_or_else(|| empty_like(&old_value));

    let mut changes = diff::diff(&old_value, &new_value, cli.key.as_deref());
    changes.retain(|c| !cli.ignore.iter().any(|p| policy::matches(p, &c.path)));
    let summary = diff::summarize(&changes);
    Ok(FileDiff {
        changes,
        summary,
        old_value,
    })
}

fn print_diff(cli: &Cli, file_diff: &FileDiff) {
    let FileDiff {
        changes,
        summary,
        old_value,
    } = file_diff;
    match cli.output.unwrap_or_default() {
        OutputFormat::Text => {
            for change in changes {
                if let Some(line) = output::render_change(change, cli.show_unchanged, !cli.no_color)
                {
                    println!("{line}");
                }
            }
            println!("{}", output::render_summary(summary));
        }
        OutputFormat::Json => {
            println!(
                "{}",
                output::render_json(changes, summary, cli.show_unchanged)
            );
        }
        OutputFormat::Patch => {
            println!("{}", output::render_json_patch(changes, old_value));
        }
    }
}

impl FileDiff {
    fn into_outcome(self, cli: &Cli) -> DiffOutcome {
        let fail_on_hit = !cli.fail_on.is_empty()
            && self.changes.iter().any(|c| {
                c.kind != diff::ChangeKind::Unchanged
                    && cli.fail_on.iter().any(|p| policy::matches(p, &c.path))
            });
        DiffOutcome {
            summary: self.summary,
            fail_on_hit,
        }
    }
}

/// Result of a diff run: the change counts plus whether any change path
/// matched a `--fail-on` pattern.
struct DiffOutcome {
    summary: diff::Summary,
    fail_on_hit: bool,
}

/// git prints nothing of its own around an external driver's output, so the
/// driver names the file itself. The exit code is always success: git reads a
/// non-zero status from a diff driver as the whole command having failed.
fn run_git_diff(cli: &Cli, path: &Path, old_file: &Path, new_file: &Path) -> anyhow::Result<()> {
    println!("{}", path.display());
    // A file git routes here may not be structured data at all, and one being
    // edited is routinely invalid for a while. Reporting that as a failure
    // makes git abort the entire diff and hide every file after this one, so
    // an unreadable side degrades to a note instead.
    if let Err(err) = diff_files(cli, old_file, new_file, Some(path)) {
        println!("  no semantic diff: {err:#}");
        println!("  run `git diff --no-ext-diff` to see this file as plain text");
    }
    Ok(())
}

/// Canonical form for git's textconv: the same document always renders the
/// same bytes, so reordered keys and reformatting produce no diff at all.
/// Output stays in the source format — git line-diffs two of these, and
/// rendering YAML as JSON would make every YAML diff unreadable.
fn run_normalize(cli: &Cli, file: &Path) -> anyhow::Result<()> {
    let canonical = cli
        .format
        .map(Ok)
        .unwrap_or_else(|| parse::detect_format(file))
        .and_then(|format| Ok((read_and_parse(file, format)?, format)))
        .and_then(|(tree, format)| match tree {
            Some(tree) => Ok(Some(format!("{}\n", write::write(&tree, format)?))),
            None => Ok(None),
        });

    match canonical {
        Ok(Some(text)) => print!("{text}"),
        Ok(None) => {} // empty or absent: nothing to canonicalise
        // git line-diffs whatever textconv prints. Passing an unreadable file
        // through unchanged degrades to the diff the user would have seen
        // without datadiff, where failing would break `git log -p` outright.
        // Copy bytes rather than text: a file in another encoding is not valid
        // UTF-8, and reading it as a string would quietly yield nothing, which
        // git reads as "no change" and hides the file entirely.
        Err(_) => {
            use std::io::Write as _;
            let raw = std::fs::read(file).unwrap_or_default();
            std::io::stdout().write_all(&raw).ok();
        }
    }
    Ok(())
}

fn run_patch(cli: &Cli, file: &Path, patch_path: &Path) -> anyhow::Result<()> {
    let format = match cli.format {
        Some(f) => f,
        None => parse::detect_format(file).context("format autodetection failed for the file")?,
    };

    let mut tree = read_and_parse(file, format)?.unwrap_or(value::Value::Null);
    let patch_text = std::fs::read_to_string(patch_path)
        .with_context(|| format!("cannot read file '{}'", patch_path.display()))?;
    let patch_doc: serde_json::Value = serde_json::from_str(&patch_text)
        .with_context(|| format!("invalid patch JSON in '{}'", patch_path.display()))?;

    patch::apply_patch(&mut tree, &patch_doc)?;

    println!("{}", serde_json::to_string_pretty(&tree.to_serde_json())?);
    Ok(())
}

fn run_completions(shell: clap_complete::Shell) -> anyhow::Result<()> {
    let mut cmd = Cli::command();
    clap_complete::generate(shell, &mut cmd, "datadiff", &mut std::io::stdout());
    Ok(())
}

fn run_convert(cli: &Cli, input: &Path, output: &Path) -> anyhow::Result<()> {
    let in_format = match cli.format {
        Some(f) => f,
        None => {
            parse::detect_format(input).context("format autodetection failed for the input file")?
        }
    };
    let out_format =
        parse::detect_format(output).context("format autodetection failed for the output file")?;

    let tree = read_and_parse(input, in_format)?.unwrap_or(value::Value::Null);
    let text = write::write(&tree, out_format)
        .with_context(|| format!("cannot convert to '{}'", output.display()))?;
    std::fs::write(output, format!("{text}\n"))
        .with_context(|| format!("cannot write file '{}'", output.display()))?;
    Ok(())
}

/// Read and parse a file; `Ok(None)` means "no document here" (see
/// [`read_source`]).
fn read_and_parse(path: &Path, format: Format) -> anyhow::Result<Option<value::Value>> {
    let Some((text, source)) = read_source(path)? else {
        return Ok(None);
    };
    parse::parse(&text, format)
        .map(Some)
        .with_context(|| format!("cannot parse {source}"))
}

/// Read two versions of a CSV file, deciding which columns hold numbers over
/// both at once (see [`parse::numeric_columns`]).
fn read_and_parse_csv_pair(
    old_path: &Path,
    new_path: &Path,
) -> anyhow::Result<(Option<value::Value>, Option<value::Value>)> {
    let read = |path: &Path| -> anyhow::Result<Option<parse::CsvTable>> {
        let Some((text, source)) = read_source(path)? else {
            return Ok(None);
        };
        parse::read_csv(&text)
            .map(Some)
            .with_context(|| format!("cannot parse {source}"))
    };
    let (old, new) = (read(old_path)?, read(new_path)?);
    let numeric = parse::numeric_columns(old.iter().chain(new.iter()));
    Ok((
        old.map(|table| table.into_value(&numeric)),
        new.map(|table| table.into_value(&numeric)),
    ))
}

/// The text of a file and a name for it in error messages. `Ok(None)` means
/// "no document here": the path is `/dev/null` (git's placeholder for the
/// missing side of an added/deleted file), the file is empty, or an empty
/// stdin was passed as `-`.
fn read_source(path: &Path) -> anyhow::Result<Option<(String, String)>> {
    if path == Path::new("/dev/null") {
        return Ok(None);
    }
    let (text, source) = if is_stdin(path) {
        let mut text = String::new();
        std::io::stdin()
            .read_to_string(&mut text)
            .context("cannot read stdin")?;
        (text, "stdin".to_string())
    } else {
        (
            std::fs::read_to_string(path)
                .with_context(|| format!("cannot read file '{}'", path.display()))?,
            format!("'{}'", path.display()),
        )
    };
    if text.trim().is_empty() {
        return Ok(None);
    }
    Ok(Some((text, source)))
}

/// `-` as a file argument means "read this side from stdin".
fn is_stdin(path: &Path) -> bool {
    path == Path::new("-")
}

/// An empty container of the same kind as `other` (or Null for scalars).
fn empty_like(other: &value::Value) -> value::Value {
    match other {
        value::Value::Object(_) => value::Value::Object(Default::default()),
        value::Value::Array(_) => value::Value::Array(Vec::new()),
        _ => value::Value::Null,
    }
}

fn main() -> ExitCode {
    // Started as `kubectl datadiff`: the arguments are kubectl's, not ours.
    if kubectl_plugin::invoked_as_plugin() {
        return kubectl_plugin::run();
    }
    dotenvy::dotenv().ok(); // optional .env in the working directory
    let cli = Cli::parse();
    if cli.no_color {
        colored::control::set_override(false);
    }

    let result = match &cli.command {
        Some(Sub::Patch { file, patch }) => run_patch(&cli, file, patch).map(|_| 0),
        Some(Sub::Convert { input, output }) => run_convert(&cli, input, output).map(|_| 0),
        Some(Sub::Completions { shell }) => run_completions(*shell).map(|_| 0),
        Some(Sub::GitDiff {
            path,
            old_file,
            new_file,
            ..
        }) => run_git_diff(&cli, path, old_file, new_file).map(|_| 0),
        Some(Sub::Normalize { file }) => run_normalize(&cli, file).map(|_| 0),
        None => run_diff(&cli).map(|outcome| {
            let policy_passed = !cli.fail_on.is_empty() && !outcome.fail_on_hit;
            if outcome.summary.total() == 0 || cli.exit_zero || policy_passed {
                0 // no differences, overridden, or no --fail-on pattern matched
            } else {
                1 // differences found (and matching --fail-on, if given)
            }
        }),
    };

    match result {
        Ok(code) => ExitCode::from(code),
        Err(err) => {
            eprintln!("error: {err:#}");
            ExitCode::from(2) // usage / IO / parse / patch error
        }
    }
}
