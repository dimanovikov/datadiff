use std::io::Write;
use std::process::{Command, Output};

use datadiff_test_support::*;

// Reuse the library-less approach: run the compiled binary and also exercise
// the library modules through the binary's behavior.

fn bin() -> Command {
    Command::new(env!("CARGO_BIN_EXE_datadiff"))
}

fn write_temp(dir: &std::path::Path, name: &str, contents: &str) -> std::path::PathBuf {
    let path = dir.join(name);
    let mut f = std::fs::File::create(&path).unwrap();
    f.write_all(contents.as_bytes()).unwrap();
    path
}

fn run(args: &[&std::path::Path], extra: &[&str]) -> Output {
    let mut cmd = bin();
    for a in args {
        cmd.arg(a);
    }
    for e in extra {
        cmd.arg(e);
    }
    cmd.arg("--no-color");
    cmd.output().unwrap()
}

fn run_with_stdin(args: &[&std::path::Path], extra: &[&str], stdin: &str) -> Output {
    let mut cmd = bin();
    for a in args {
        cmd.arg(a);
    }
    for e in extra {
        cmd.arg(e);
    }
    cmd.arg("--no-color");
    cmd.stdin(std::process::Stdio::piped());
    cmd.stdout(std::process::Stdio::piped());
    cmd.stderr(std::process::Stdio::piped());
    let mut child = cmd.spawn().unwrap();
    {
        let mut sin = child.stdin.take().unwrap();
        // A usage error exits 2 without reading stdin, closing the pipe while we
        // are still writing to it. A broken pipe here is the expected outcome,
        // not a test failure.
        match sin.write_all(stdin.as_bytes()) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::BrokenPipe => {}
            Err(e) => panic!("writing to child stdin failed: {e}"),
        }
        // Dropping `sin` closes stdin so the child sees EOF and can finish reading.
    }
    child.wait_with_output().unwrap()
}

#[test]
fn reordered_keys_is_no_change() {
    let dir = tempfile_dir();
    let a = write_temp(
        &dir,
        "a.json",
        r#"{"name": "app", "replicas": 3, "tags": ["x", "y"]}"#,
    );
    let b = write_temp(
        &dir,
        "b.json",
        r#"{"tags": ["x", "y"], "replicas": 3, "name": "app"}"#,
    );
    let out = run(&[&a, &b], &[]);
    assert_eq!(out.status.code(), Some(0));
    let stdout = String::from_utf8(out.stdout).unwrap();
    assert!(stdout.contains("0 changes"), "stdout: {stdout}");
}

#[test]
fn reordered_array_with_key_is_no_change() {
    let dir = tempfile_dir();
    let a = write_temp(
        &dir,
        "a.json",
        r#"{"users": [{"id": 1, "name": "ann"}, {"id": 2, "name": "bob"}]}"#,
    );
    let b = write_temp(
        &dir,
        "b.json",
        r#"{"users": [{"id": 2, "name": "bob"}, {"id": 1, "name": "ann"}]}"#,
    );
    let out = run(&[&a, &b], &["--key", "id"]);
    assert_eq!(out.status.code(), Some(0));
    let stdout = String::from_utf8(out.stdout).unwrap();
    assert!(stdout.contains("0 changes"), "stdout: {stdout}");
}

#[test]
fn env_key_variable_matches_key_flag() {
    let dir = tempfile_dir();
    let a = write_temp(
        &dir,
        "a.json",
        r#"{"users": [{"id": 1, "name": "ann"}, {"id": 2, "name": "bob"}]}"#,
    );
    let b = write_temp(
        &dir,
        "b.json",
        r#"{"users": [{"id": 2, "name": "bob"}, {"id": 1, "name": "ann"}]}"#,
    );
    let out = bin()
        .arg(&a)
        .arg(&b)
        .arg("--no-color")
        .env("DATADIFF_KEY", "id")
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0));
    let stdout = String::from_utf8(out.stdout).unwrap();
    assert!(stdout.contains("0 changes"), "stdout: {stdout}");
}

#[test]
fn nested_change_reports_data_path() {
    let dir = tempfile_dir();
    let a = write_temp(&dir, "a.json", r#"{"services": {"web": {"replicas": 2}}}"#);
    let b = write_temp(&dir, "b.json", r#"{"services": {"web": {"replicas": 5}}}"#);
    let out = run(&[&a, &b], &[]);
    assert_eq!(out.status.code(), Some(1));
    let stdout = String::from_utf8(out.stdout).unwrap();
    assert!(
        stdout.contains("~ services.web.replicas: 2 → 5"),
        "stdout: {stdout}"
    );
    assert!(stdout.contains("1 change (0 added, 0 removed, 1 modified)"));
}

#[test]
fn int_and_float_are_equal() {
    let dir = tempfile_dir();
    let a = write_temp(&dir, "a.json", r#"{"version": 1}"#);
    let b = write_temp(&dir, "b.json", r#"{"version": 1.0}"#);
    let out = run(&[&a, &b], &[]);
    assert_eq!(out.status.code(), Some(0));
}

#[test]
fn csv_with_key_modified_added_removed_rows() {
    let dir = tempfile_dir();
    let a = write_temp(
        &dir,
        "a.csv",
        "id,name,price\n100,apple,10\n200,pear,20\n300,plum,30\n",
    );
    let b = write_temp(
        &dir,
        "b.csv",
        "id,name,price\n200,pear,20\n100,apple,12\n400,cherry,40\n",
    );
    let out = run(&[&a, &b], &["--key", "id"]);
    assert_eq!(out.status.code(), Some(1));
    let stdout = String::from_utf8(out.stdout).unwrap();
    assert!(
        stdout.contains("~ $[id=100].price: 10 → 12"),
        "stdout: {stdout}"
    );
    assert!(stdout.contains("+ $[id=400]:"), "stdout: {stdout}");
    assert!(stdout.contains("- $[id=300]:"), "stdout: {stdout}");
    assert!(
        stdout.contains("3 changes (1 added, 1 removed, 1 modified)"),
        "stdout: {stdout}"
    );
}

#[test]
fn csv_without_key_matches_by_row_number() {
    let dir = tempfile_dir();
    let a = write_temp(&dir, "a.csv", "id,price\n1,10\n2,20\n");
    let b = write_temp(&dir, "b.csv", "id,price\n2,20\n1,10\n");
    // Same rows reordered: without --key this is a positional diff.
    let out = run(&[&a, &b], &[]);
    assert_eq!(out.status.code(), Some(1));
}

/// Diffs a one-column CSV cell changing from `old` to `new`.
fn csv_cell_change(old: &str, new: &str) -> Output {
    let dir = tempfile_dir();
    let a = write_temp(&dir, "a.csv", &format!("id,v\n1,{old}\n"));
    let b = write_temp(&dir, "b.csv", &format!("id,v\n1,{new}\n"));
    run(&[&a, &b], &["--key", "id"])
}

#[test]
fn csv_leading_zeros_are_not_dropped() {
    // Zip codes, article numbers: 00544 and 544 are different values.
    for (old, new) in [("00544", "544"), ("-007", "-7"), ("0123.5", "123.5")] {
        let out = csv_cell_change(old, new);
        let stdout = String::from_utf8(out.stdout).unwrap();
        assert_eq!(out.status.code(), Some(1), "{old} -> {new}: {stdout}");
        assert!(stdout.contains(&format!("\"{old}\"")), "stdout: {stdout}");
    }
}

#[test]
fn csv_words_are_not_parsed_as_special_floats() {
    // "Nan" is a name, not NaN: identical cells must not differ.
    let out = csv_cell_change("Nan", "Nan");
    assert_eq!(out.status.code(), Some(0), "{:?}", out);
    // "inf" and "Infinity" are different text, not the same infinity.
    let out = csv_cell_change("inf", "Infinity");
    assert_eq!(out.status.code(), Some(1), "{:?}", out);
}

#[test]
fn csv_integers_beyond_i64_keep_every_digit() {
    // A 20-digit account number must not collapse into a rounded float.
    let out = csv_cell_change("12345678901234567890", "12345678901234567891");
    let stdout = String::from_utf8(out.stdout).unwrap();
    assert_eq!(out.status.code(), Some(1), "stdout: {stdout}");
}

#[test]
fn csv_equal_numbers_in_different_notation_stay_equal() {
    for (old, new) in [
        ("100", "100.0"),
        ("0.5", "0.50"),
        ("0", "0"),
        ("1e3", "1000"),
    ] {
        let out = csv_cell_change(old, new);
        assert_eq!(out.status.code(), Some(0), "{old} -> {new}: {:?}", out);
    }
}

#[test]
fn csv_code_with_an_exponent_stays_text_in_a_column_of_codes() {
    // A column is numeric only if all of its cells are. Codes like A-17 make
    // this one a column of codes, where 1E5 is a code and not 100000.
    let dir = tempfile_dir();
    let old = write_temp(&dir, "old.csv", "id,sku\n1,A-17\n2,1E5\n");
    let new = write_temp(&dir, "new.csv", "id,sku\n1,A-17\n2,100000\n");

    let out = run(&[&old, &new], &["--key", "id"]);

    let stdout = String::from_utf8(out.stdout).unwrap();
    assert_eq!(out.status.code(), Some(1), "stdout: {stdout}");
    assert!(
        stdout.contains("\"1E5\" \u{2192} \"100000\""),
        "stdout: {stdout}"
    );
}

#[test]
fn csv_column_of_numbers_keeps_notation_equal() {
    let dir = tempfile_dir();
    let old = write_temp(&dir, "old.csv", "id,qty\n1,100\n2,1e3\n");
    let new = write_temp(&dir, "new.csv", "id,qty\n1,100.0\n2,1000\n");

    let out = run(&[&old, &new], &["--key", "id"]);

    assert_eq!(out.status.code(), Some(0), "{:?}", out);
}

#[test]
fn csv_column_type_is_decided_over_both_files() {
    // Deciding per file would make qty numeric in the old file and text in
    // the new one, and report the untouched row 1 as 100 -> "100".
    let dir = tempfile_dir();
    let old = write_temp(&dir, "old.csv", "id,qty\n1,100\n2,200\n");
    let new = write_temp(&dir, "new.csv", "id,qty\n1,100\n2,N/A\n");

    let out = run(&[&old, &new], &["--key", "id"]);

    let stdout = String::from_utf8(out.stdout).unwrap();
    assert_eq!(out.status.code(), Some(1), "stdout: {stdout}");
    assert!(stdout.contains("1 change "), "stdout: {stdout}");
    assert!(!stdout.contains("[id=1]"), "stdout: {stdout}");
}

#[test]
fn normalize_keeps_a_code_in_a_column_of_codes_as_written() {
    let dir = tempfile_dir();
    let file = write_temp(&dir, "parts.csv", "id,sku\n1,A-17\n2,1E5\n");

    let out = run_raw(&["normalize", &file.display().to_string()]);

    let stdout = String::from_utf8(out.stdout).unwrap();
    assert!(stdout.contains("1E5"), "stdout: {stdout}");
}

#[test]
fn missing_file_exits_2() {
    let dir = tempfile_dir();
    let b = write_temp(&dir, "b.json", "{}");
    let missing = dir.join("nope.json");
    let out = run(&[&missing, &b], &[]);
    assert_eq!(out.status.code(), Some(2));
}

#[test]
fn empty_old_file_reports_everything_added() {
    let dir = tempfile_dir();
    let a = write_temp(&dir, "a.json", "");
    let b = write_temp(
        &dir,
        "b.json",
        r#"{"replicas": 5, "spec": {"image": "app:1"}}"#,
    );
    let out = run(&[&a, &b], &[]);
    assert_eq!(out.status.code(), Some(1));
    let stdout = String::from_utf8(out.stdout).unwrap();
    assert!(stdout.contains("+ replicas: 5"), "stdout: {stdout}");
    assert!(stdout.contains("+ spec:"), "stdout: {stdout}");
    assert!(
        stdout.contains("2 changes (2 added, 0 removed, 0 modified)"),
        "stdout: {stdout}"
    );
}

#[test]
fn empty_new_file_reports_everything_removed() {
    let dir = tempfile_dir();
    let a = write_temp(&dir, "a.json", r#"{"replicas": 5}"#);
    let b = write_temp(&dir, "b.json", "");
    let out = run(&[&a, &b], &[]);
    assert_eq!(out.status.code(), Some(1));
    let stdout = String::from_utf8(out.stdout).unwrap();
    assert!(stdout.contains("- replicas: 5"), "stdout: {stdout}");
}

#[test]
fn dev_null_side_is_treated_as_missing() {
    // git external diff passes /dev/null for added/deleted files
    let dir = tempfile_dir();
    let b = write_temp(&dir, "b.json", r#"{"replicas": 5}"#);
    let dev_null = std::path::Path::new("/dev/null").to_path_buf();
    let out = run(&[&dev_null, &b], &[]);
    assert_eq!(out.status.code(), Some(1));
    let stdout = String::from_utf8(out.stdout).unwrap();
    assert!(stdout.contains("+ replicas: 5"), "stdout: {stdout}");
}

#[test]
fn stdin_side_diffs_against_file() {
    let dir = tempfile_dir();
    let b = write_temp(&dir, "b.json", r#"{"replicas": 5, "name": "app"}"#);
    let dash = std::path::Path::new("-").to_path_buf();
    let out = run_with_stdin(&[&dash, &b], &["--format", "json"], r#"{"replicas": 3}"#);
    assert_eq!(out.status.code(), Some(1));
    let stdout = String::from_utf8(out.stdout).unwrap();
    assert!(stdout.contains("~ replicas: 3 → 5"), "stdout: {stdout}");
    assert!(stdout.contains("+ name: \"app\""), "stdout: {stdout}");
}

#[test]
fn stdin_no_differences_exits_0() {
    let dir = tempfile_dir();
    let a = write_temp(&dir, "a.yaml", "replicas: 3\nname: app\n");
    let dash = std::path::Path::new("-").to_path_buf();
    // Key order differs from the file; semantically the same document.
    let out = run_with_stdin(
        &[&a, &dash],
        &["--format", "yaml"],
        "name: app\nreplicas: 3\n",
    );
    assert_eq!(out.status.code(), Some(0));
    let stdout = String::from_utf8(out.stdout).unwrap();
    assert!(stdout.contains("0 changes"), "stdout: {stdout}");
}

#[test]
fn stdin_without_format_exits_2() {
    let dir = tempfile_dir();
    let b = write_temp(&dir, "b.json", "{}");
    let dash = std::path::Path::new("-").to_path_buf();
    let out = run_with_stdin(&[&dash, &b], &[], "{}");
    assert_eq!(out.status.code(), Some(2));
    let stderr = String::from_utf8(out.stderr).unwrap();
    assert!(
        stderr.contains("cannot detect format of stdin"),
        "stderr: {stderr}"
    );
}

#[test]
fn both_sides_stdin_exits_2() {
    let dash = std::path::Path::new("-").to_path_buf();
    let out = run_with_stdin(&[&dash, &dash], &["--format", "json"], "{}");
    assert_eq!(out.status.code(), Some(2));
    let stderr = String::from_utf8(out.stderr).unwrap();
    assert!(
        stderr.contains("stdin can only be read once"),
        "stderr: {stderr}"
    );
}

#[test]
fn empty_stdin_side_reports_everything_added() {
    let dir = tempfile_dir();
    let b = write_temp(&dir, "b.json", r#"{"replicas": 5}"#);
    let dash = std::path::Path::new("-").to_path_buf();
    let out = run_with_stdin(&[&dash, &b], &["--format", "json"], "");
    assert_eq!(out.status.code(), Some(1));
    let stdout = String::from_utf8(out.stdout).unwrap();
    assert!(stdout.contains("+ replicas: 5"), "stdout: {stdout}");
}

#[test]
fn invalid_format_exits_2() {
    let dir = tempfile_dir();
    let a = write_temp(&dir, "a.json", "{not json");
    let b = write_temp(&dir, "b.json", "{}");
    let out = run(&[&a, &b], &[]);
    assert_eq!(out.status.code(), Some(2));
}

#[test]
fn added_and_removed_object_keys() {
    let dir = tempfile_dir();
    let a = write_temp(&dir, "a.yaml", "keep: 1\ndrop: 2\n");
    let b = write_temp(&dir, "b.yaml", "keep: 1\nnew: 3\n");
    let out = run(&[&a, &b], &[]);
    assert_eq!(out.status.code(), Some(1));
    let stdout = String::from_utf8(out.stdout).unwrap();
    assert!(stdout.contains("- drop: 2"), "stdout: {stdout}");
    assert!(stdout.contains("+ new: 3"), "stdout: {stdout}");
}

#[test]
fn show_unchanged_prints_equal_lines() {
    let dir = tempfile_dir();
    let a = write_temp(&dir, "a.json", r#"{"same": true, "diff": 1}"#);
    let b = write_temp(&dir, "b.json", r#"{"same": true, "diff": 2}"#);
    let out = run(&[&a, &b], &["--show-unchanged"]);
    let stdout = String::from_utf8(out.stdout).unwrap();
    assert!(stdout.contains("= same"), "stdout: {stdout}");
    assert!(stdout.contains("~ diff: 1 → 2"), "stdout: {stdout}");
}

#[test]
fn json_output_reports_changes() {
    let dir = tempfile_dir();
    let a = write_temp(&dir, "a.yaml", "keep: 1\ndrop: 2\nchange: 3\n");
    let b = write_temp(&dir, "b.yaml", "keep: 1\nnew: 4\nchange: 5\n");
    let out = run(&[&a, &b], &["--output", "json"]);
    assert_eq!(out.status.code(), Some(1));
    let stdout = String::from_utf8(out.stdout).unwrap();
    let doc: serde_json::Value =
        serde_json::from_str(&stdout).unwrap_or_else(|e| panic!("invalid JSON: {e}\n{stdout}"));
    assert_eq!(doc["summary"]["added"], 1);
    assert_eq!(doc["summary"]["removed"], 1);
    assert_eq!(doc["summary"]["modified"], 1);
    assert_eq!(doc["summary"]["total"], 3);
    let changes = doc["changes"].as_array().unwrap();
    assert_eq!(changes.len(), 3, "stdout: {stdout}");
    let modified = changes
        .iter()
        .find(|c| c["type"] == "modified")
        .expect("a modified entry");
    assert_eq!(modified["path"], "change");
    assert_eq!(modified["old"], 3);
    assert_eq!(modified["new"], 5);
    let added = changes.iter().find(|c| c["type"] == "added").unwrap();
    assert_eq!(added["path"], "new");
    assert!(added["old"].is_null());
    assert_eq!(added["new"], 4);
}

#[test]
fn json_output_empty_diff_exits_0() {
    let dir = tempfile_dir();
    let a = write_temp(&dir, "a.json", r#"{"same": 1}"#);
    let b = write_temp(&dir, "b.json", r#"{"same": 1}"#);
    let out = run(&[&a, &b], &["--output", "json"]);
    assert_eq!(out.status.code(), Some(0));
    let stdout = String::from_utf8(out.stdout).unwrap();
    let doc: serde_json::Value = serde_json::from_str(&stdout).unwrap();
    assert_eq!(doc["changes"].as_array().unwrap().len(), 0);
    assert_eq!(doc["summary"]["total"], 0);
}

#[test]
fn json_output_show_unchanged_includes_unchanged_entries() {
    let dir = tempfile_dir();
    let a = write_temp(&dir, "a.json", r#"{"same": true, "diff": 1}"#);
    let b = write_temp(&dir, "b.json", r#"{"same": true, "diff": 2}"#);
    let out = run(&[&a, &b], &["--output", "json", "--show-unchanged"]);
    let stdout = String::from_utf8(out.stdout).unwrap();
    let doc: serde_json::Value = serde_json::from_str(&stdout).unwrap();
    let changes = doc["changes"].as_array().unwrap();
    assert!(
        changes
            .iter()
            .any(|c| c["type"] == "unchanged" && c["path"] == "same"),
        "stdout: {stdout}"
    );
}

#[test]
fn patch_round_trip_json() {
    let dir = tempfile_dir();
    let a = write_temp(
        &dir,
        "a.json",
        r#"{"keep": 1, "drop": 2, "change": 3, "nested": {"x": "old"}}"#,
    );
    let b = write_temp(
        &dir,
        "b.json",
        r#"{"keep": 1, "new": 4, "change": 5, "nested": {"x": "new"}}"#,
    );
    // Generate the patch.
    let diff_out = run(&[&a, &b], &["--output", "json"]);
    assert_eq!(diff_out.status.code(), Some(1));
    let patch = write_temp(
        &dir,
        "patch.json",
        &String::from_utf8(diff_out.stdout).unwrap(),
    );
    // Apply it to `a`.
    let out = bin().arg("patch").arg(&a).arg(&patch).output().unwrap();
    assert_eq!(out.status.code(), Some(0), "stderr: {:?}", out.stderr);
    let patched = write_temp(
        &dir,
        "patched.json",
        &String::from_utf8(out.stdout).unwrap(),
    );
    // The patched document must have no differences against `b`.
    let check = run(&[&patched, &b], &[]);
    assert_eq!(check.status.code(), Some(0));
}

#[test]
fn patch_round_trip_yaml_with_key() {
    let dir = tempfile_dir();
    let a = write_temp(
        &dir,
        "a.yaml",
        "users:\n  - id: 1\n    name: ann\n  - id: 2\n    name: bob\n  - id: 3\n    name: cid\n",
    );
    let b = write_temp(
        &dir,
        "b.yaml",
        "users:\n  - id: 2\n    name: bob\n  - id: 1\n    name: anne\n  - id: 4\n    name: dan\n",
    );
    let diff_out = run(&[&a, &b], &["--key", "id", "--output", "json"]);
    assert_eq!(diff_out.status.code(), Some(1));
    let patch = write_temp(
        &dir,
        "patch.json",
        &String::from_utf8(diff_out.stdout).unwrap(),
    );
    let out = bin().arg("patch").arg(&a).arg(&patch).output().unwrap();
    assert_eq!(out.status.code(), Some(0), "stderr: {:?}", out.stderr);
    let patched = write_temp(
        &dir,
        "patched.json",
        &String::from_utf8(out.stdout).unwrap(),
    );
    let check = run(&[&patched, &b], &["--key", "id", "--format", "yaml"]);
    assert_eq!(check.status.code(), Some(0));
}

#[test]
fn patch_csv_with_key() {
    let dir = tempfile_dir();
    let a = write_temp(
        &dir,
        "a.csv",
        "id,name,price\n100,apple,10\n200,pear,20\n300,plum,30\n",
    );
    let b = write_temp(
        &dir,
        "b.csv",
        "id,name,price\n200,pear,20\n100,apple,12\n400,cherry,40\n",
    );
    let diff_out = run(&[&a, &b], &["--key", "id", "--output", "json"]);
    let patch = write_temp(
        &dir,
        "patch.json",
        &String::from_utf8(diff_out.stdout).unwrap(),
    );
    let out = bin().arg("patch").arg(&a).arg(&patch).output().unwrap();
    assert_eq!(out.status.code(), Some(0), "stderr: {:?}", out.stderr);
    let stdout = String::from_utf8(out.stdout).unwrap();
    let doc: serde_json::Value = serde_json::from_str(&stdout).unwrap();
    let rows = doc.as_array().unwrap();
    assert_eq!(rows.len(), 3, "stdout: {stdout}");
    let apple = rows.iter().find(|r| r["id"] == 100).unwrap();
    assert_eq!(apple["price"], 12);
    assert!(rows.iter().any(|r| r["id"] == 400));
    assert!(!rows.iter().any(|r| r["id"] == 300));
}

#[test]
fn patch_unresolvable_path_exits_2() {
    let dir = tempfile_dir();
    let a = write_temp(&dir, "a.json", r#"{"keep": 1}"#);
    let patch = write_temp(
        &dir,
        "patch.json",
        r#"{"changes": [{"type": "removed", "path": "nope.key", "old": 1, "new": null}], "summary": {"added": 0, "removed": 1, "modified": 0, "total": 1}}"#,
    );
    let out = bin().arg("patch").arg(&a).arg(&patch).output().unwrap();
    assert_eq!(out.status.code(), Some(2));
}

#[test]
fn patch_invalid_json_exits_2() {
    let dir = tempfile_dir();
    let a = write_temp(&dir, "a.json", r#"{"keep": 1}"#);
    let patch = write_temp(&dir, "patch.json", "{not json");
    let out = bin().arg("patch").arg(&a).arg(&patch).output().unwrap();
    assert_eq!(out.status.code(), Some(2));
}

#[test]
fn exit_zero_overrides_differences_exit_code() {
    let dir = tempfile_dir();
    let a = write_temp(&dir, "a.json", r#"{"v": 1}"#);
    let b = write_temp(&dir, "b.json", r#"{"v": 2}"#);
    let out = run(&[&a, &b], &["--exit-zero"]);
    assert_eq!(out.status.code(), Some(0));
    let stdout = String::from_utf8(out.stdout).unwrap();
    assert!(stdout.contains("1 change ("), "stdout: {stdout}");
    // Errors still exit 2.
    let missing = dir.join("nope.json");
    let out = run(&[&missing, &b], &["--exit-zero"]);
    assert_eq!(out.status.code(), Some(2));
}

#[test]
fn xml_change_reports_data_path() {
    let dir = tempfile_dir();
    let a = write_temp(
        &dir,
        "a.xml",
        r#"<server><port>8080</port><tls enabled="false" version="1.2"/></server>"#,
    );
    let b = write_temp(
        &dir,
        "b.xml",
        r#"<server><port>9090</port><tls version="1.3" enabled="false"/></server>"#,
    );
    let out = run(&[&a, &b], &[]);
    assert_eq!(out.status.code(), Some(1));
    let stdout = String::from_utf8(out.stdout).unwrap();
    // The root element name is dropped by quick-xml; element text is
    // reported under `$text`, attributes under `@name`.
    assert!(stdout.contains("~ port.$text:"), "stdout: {stdout}");
    assert!(stdout.contains("~ tls.@version:"), "stdout: {stdout}");
}

#[test]
fn xml_reordered_keys_and_attributes_is_no_change() {
    let dir = tempfile_dir();
    let a = write_temp(
        &dir,
        "a.xml",
        r#"<server><host>a</host><port>1</port></server>"#,
    );
    let b = write_temp(
        &dir,
        "b.xml",
        r#"<server><port>1</port><host>a</host></server>"#,
    );
    let out = run(&[&a, &b], &[]);
    assert_eq!(out.status.code(), Some(0));
}

#[test]
fn invalid_xml_exits_2() {
    let dir = tempfile_dir();
    let a = write_temp(&dir, "a.xml", "<unclosed>");
    let b = write_temp(&dir, "b.xml", "<a/>");
    let out = run(&[&a, &b], &[]);
    assert_eq!(out.status.code(), Some(2));
}

#[test]
fn convert_yaml_to_json() {
    let dir = tempfile_dir();
    let a = write_temp(&dir, "a.yaml", "spec:\n  replicas: 3\n  name: app\n");
    let out_path = dir.join("out.json");
    let out = bin()
        .arg("convert")
        .arg(&a)
        .arg(&out_path)
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0), "stderr: {:?}", out.stderr);
    let doc: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&out_path).unwrap()).unwrap();
    assert_eq!(doc["spec"]["replicas"], 3);
    assert_eq!(doc["spec"]["name"], "app");
}

#[test]
fn convert_json_to_csv_round_trip() {
    let dir = tempfile_dir();
    let a = write_temp(
        &dir,
        "a.json",
        r#"[{"id": 1, "price": 10}, {"id": 2, "price": 20}]"#,
    );
    let out_path = dir.join("out.csv");
    let out = bin()
        .arg("convert")
        .arg(&a)
        .arg(&out_path)
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0), "stderr: {:?}", out.stderr);
    // Converting back to JSON yields the same values.
    let back = dir.join("back.json");
    let out = bin()
        .arg("convert")
        .arg(&out_path)
        .arg(&back)
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0), "stderr: {:?}", out.stderr);
    let check = run(&[&a, &back], &[]);
    assert_eq!(check.status.code(), Some(0));
}

#[test]
fn convert_non_object_root_to_toml_exits_2() {
    let dir = tempfile_dir();
    let a = write_temp(&dir, "a.json", r#"[1, 2, 3]"#);
    let out_path = dir.join("out.toml");
    let out = bin()
        .arg("convert")
        .arg(&a)
        .arg(&out_path)
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2));
}

#[test]
fn convert_nested_object_to_csv_exits_2() {
    let dir = tempfile_dir();
    let a = write_temp(&dir, "a.json", r#"[{"id": 1, "nested": {"x": 1}}]"#);
    let out_path = dir.join("out.csv");
    let out = bin()
        .arg("convert")
        .arg(&a)
        .arg(&out_path)
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2));
}

#[test]
fn fail_on_matching_pattern_exits_1() {
    let dir = tempfile_dir();
    let a = write_temp(&dir, "a.yaml", "spec:\n  replicas: 3\n  note: a\n");
    let b = write_temp(&dir, "b.yaml", "spec:\n  replicas: 5\n  note: b\n");
    let out = run(&[&a, &b], &["--fail-on", "spec.replicas"]);
    assert_eq!(out.status.code(), Some(1));
}

#[test]
fn fail_on_non_matching_pattern_exits_0_but_prints() {
    let dir = tempfile_dir();
    let a = write_temp(&dir, "a.yaml", "spec:\n  replicas: 3\n  note: a\n");
    let b = write_temp(&dir, "b.yaml", "spec:\n  replicas: 5\n  note: b\n");
    let out = run(&[&a, &b], &["--fail-on", "spec.image"]);
    assert_eq!(out.status.code(), Some(0));
    let stdout = String::from_utf8(out.stdout).unwrap();
    assert!(stdout.contains("2 changes"), "stdout: {stdout}");
}

#[test]
fn fail_on_glob_pattern() {
    let dir = tempfile_dir();
    let a = write_temp(&dir, "a.yaml", "spec:\n  replicas: 3\n");
    let b = write_temp(&dir, "b.yaml", "spec:\n  replicas: 5\n");
    let out = run(&[&a, &b], &["--fail-on", "*.replicas"]);
    assert_eq!(out.status.code(), Some(1));
    // A prefix pattern matches nested paths.
    let out = run(&[&a, &b], &["--fail-on", "spec"]);
    assert_eq!(out.status.code(), Some(1));
}

#[test]
fn fail_on_env_variable() {
    let dir = tempfile_dir();
    let a = write_temp(&dir, "a.yaml", "spec:\n  replicas: 3\n");
    let b = write_temp(&dir, "b.yaml", "spec:\n  replicas: 5\n");
    let out = bin()
        .arg(&a)
        .arg(&b)
        .arg("--no-color")
        .env("DATADIFF_FAIL_ON", "spec.replicas")
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1));
}

#[test]
fn patch_output_replaces_modified_value() {
    let dir = tempfile_dir();
    let a = write_temp(&dir, "a.yaml", "spec:\n  replicas: 3\n");
    let b = write_temp(&dir, "b.yaml", "spec:\n  replicas: 5\n");
    let out = run(&[&a, &b], &["--output", "patch"]);
    assert_eq!(out.status.code(), Some(1));
    let stdout = String::from_utf8(out.stdout).unwrap();
    let doc: serde_json::Value =
        serde_json::from_str(&stdout).unwrap_or_else(|e| panic!("invalid JSON: {e}\n{stdout}"));
    let ops = doc.as_array().unwrap();
    assert_eq!(
        ops,
        &vec![serde_json::json!({"op": "replace", "path": "/spec/replicas", "value": 5})],
        "stdout: {stdout}"
    );
}

#[test]
fn patch_output_empty_diff_exits_0() {
    let dir = tempfile_dir();
    let a = write_temp(&dir, "a.json", r#"{"same": 1}"#);
    let b = write_temp(&dir, "b.json", r#"{"same": 1}"#);
    let out = run(&[&a, &b], &["--output", "patch"]);
    assert_eq!(out.status.code(), Some(0));
    let stdout = String::from_utf8(out.stdout).unwrap();
    let doc: serde_json::Value = serde_json::from_str(&stdout).unwrap();
    assert_eq!(doc.as_array().unwrap().len(), 0, "stdout: {stdout}");
}

#[test]
fn patch_output_skips_unchanged_with_show_unchanged() {
    let dir = tempfile_dir();
    let a = write_temp(&dir, "a.json", r#"{"same": true, "diff": 1}"#);
    let b = write_temp(&dir, "b.json", r#"{"same": true, "diff": 2}"#);
    let out = run(&[&a, &b], &["--output", "patch", "--show-unchanged"]);
    let stdout = String::from_utf8(out.stdout).unwrap();
    let doc: serde_json::Value = serde_json::from_str(&stdout).unwrap();
    let ops = doc.as_array().unwrap();
    assert_eq!(ops.len(), 1, "stdout: {stdout}");
    assert_eq!(ops[0]["path"], "/diff");
}

#[test]
fn patch_output_with_key_resolves_indices() {
    let dir = tempfile_dir();
    let a = write_temp(
        &dir,
        "a.json",
        r#"{"users": [{"id": 1, "n": "a"}, {"id": 2, "n": "b"}, {"id": 3, "n": "c"}, {"id": 4, "n": "d"}]}"#,
    );
    let b = write_temp(
        &dir,
        "b.json",
        r#"{"users": [{"id": 1, "n": "a2"}, {"id": 3, "n": "c"}, {"id": 5, "n": "e"}]}"#,
    );
    let out = run(&[&a, &b], &["--key", "id", "--output", "patch"]);
    assert_eq!(out.status.code(), Some(1));
    let stdout = String::from_utf8(out.stdout).unwrap();
    let doc: serde_json::Value =
        serde_json::from_str(&stdout).unwrap_or_else(|e| panic!("invalid JSON: {e}\n{stdout}"));
    let ops = doc.as_array().unwrap();
    assert_eq!(
        ops,
        &vec![
            // Key lookups resolve to old-tree indices; replaces first.
            serde_json::json!({"op": "replace", "path": "/users/0/n", "value": "a2"}),
            // Removals of one array go in descending index order, so
            // applying them does not shift the remaining indices.
            serde_json::json!({"op": "remove", "path": "/users/3"}),
            serde_json::json!({"op": "remove", "path": "/users/1"}),
            // A keyed element absent in the old tree appends via `-`.
            serde_json::json!({"op": "add", "path": "/users/-", "value": {"id": 5, "n": "e"}}),
        ],
        "stdout: {stdout}"
    );
}

#[test]
fn convert_yaml_to_xml() {
    let dir = tempfile_dir();
    let a = write_temp(&dir, "a.yaml", "spec:\n  replicas: 3\n  name: app\n");
    let out_path = dir.join("out.xml");
    let out = bin()
        .arg("convert")
        .arg(&a)
        .arg(&out_path)
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0), "stderr: {:?}", out.stderr);
    let xml = std::fs::read_to_string(&out_path).unwrap();
    // The root element name is not retained by parsing; it is always `root`.
    assert!(xml.contains("<root>"), "xml: {xml}");
    assert!(xml.contains("<replicas>3</replicas>"), "xml: {xml}");
}

#[test]
fn convert_xml_round_trip() {
    let dir = tempfile_dir();
    let a = write_temp(
        &dir,
        "a.xml",
        r#"<server><port>8080</port><tls enabled="false" version="1.2"/></server>"#,
    );
    let out_path = dir.join("out.xml");
    let out = bin()
        .arg("convert")
        .arg(&a)
        .arg(&out_path)
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0), "stderr: {:?}", out.stderr);
    let xml = std::fs::read_to_string(&out_path).unwrap();
    // Attributes survive the round trip via the `@name` mapping.
    assert!(xml.contains(r#"enabled="false""#), "xml: {xml}");
    // The written file diffs clean against the original.
    let check = run(&[&a, &out_path], &[]);
    assert_eq!(
        check.status.code(),
        Some(0),
        "stdout: {:?}",
        String::from_utf8(check.stdout)
    );
}

#[test]
fn convert_non_object_root_to_xml_exits_2() {
    let dir = tempfile_dir();
    let a = write_temp(&dir, "a.json", r#"[1, 2, 3]"#);
    let out_path = dir.join("out.xml");
    let out = bin()
        .arg("convert")
        .arg(&a)
        .arg(&out_path)
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2));
    let stderr = String::from_utf8(out.stderr).unwrap();
    assert!(
        stderr.contains("the document root is not an object"),
        "stderr: {stderr}"
    );
}

#[test]
fn completions_print_a_script_for_each_shell() {
    for shell in ["bash", "zsh", "fish", "powershell", "elvish"] {
        let out = run_raw(&["completions", shell]);
        assert_eq!(out.status.code(), Some(0), "{shell}: {:?}", out);
        let stdout = String::from_utf8(out.stdout).unwrap();
        assert!(!stdout.trim().is_empty(), "{shell}: empty script");
        assert!(stdout.contains("datadiff"), "{shell}: {stdout}");
    }
}

#[test]
fn completions_with_an_unknown_shell_exit_2() {
    let out = run_raw(&["completions", "tcsh"]);
    assert_eq!(out.status.code(), Some(2));
}

// ---- git integration ----

/// Run the binary with raw string arguments (the git subcommands take their
/// own argument shapes rather than the OLD/NEW pair).
fn run_raw(args: &[&str]) -> Output {
    let mut cmd = bin();
    for a in args {
        cmd.arg(a);
    }
    cmd.output().unwrap()
}

/// git invokes a diff driver as: path old-file old-hex old-mode new-file
/// new-hex new-mode. Only the second and fifth carry the two versions.
fn git_seven(path: &str, old: &std::path::Path, new: &std::path::Path) -> Vec<String> {
    vec![
        path.to_string(),
        old.display().to_string(),
        "0f74d10".to_string(),
        "100644".to_string(),
        new.display().to_string(),
        "593c038".to_string(),
        "100644".to_string(),
    ]
}

#[test]
fn git_diff_compares_the_second_and_fifth_arguments() {
    let dir = tempfile_dir();
    let old = write_temp(&dir, "old.json", r#"{"replicas": 3}"#);
    let new = write_temp(&dir, "new.json", r#"{"replicas": 5}"#);

    let seven = git_seven("deploy.json", &old, &new);
    let mut args = vec!["git-diff", "--no-color"];
    args.extend(seven.iter().map(String::as_str));
    let out = run_raw(&args);

    let stdout = String::from_utf8(out.stdout).unwrap();
    assert!(
        stdout.contains("~ replicas: 3 \u{2192} 5"),
        "stdout: {stdout}"
    );
}

#[test]
fn git_diff_exits_zero_when_changes_are_found() {
    // git treats a non-zero exit from a diff driver as a failure of the whole
    // command, so the driver must report differences through its output only.
    let dir = tempfile_dir();
    let old = write_temp(&dir, "old.json", r#"{"replicas": 3}"#);
    let new = write_temp(&dir, "new.json", r#"{"replicas": 5}"#);

    let seven = git_seven("deploy.json", &old, &new);
    let mut args = vec!["git-diff", "--no-color"];
    args.extend(seven.iter().map(String::as_str));
    let out = run_raw(&args);

    assert_eq!(out.status.code(), Some(0));
}

#[test]
fn git_diff_takes_the_format_from_the_named_path() {
    // git stages the two versions in temporary files. Their names are not
    // guaranteed to carry the original extension, so the format has to come
    // from the first argument, which is always the real path.
    let dir = tempfile_dir();
    let old = write_temp(&dir, "blob_a", "replicas: 3\n");
    let new = write_temp(&dir, "blob_b", "replicas: 5\n");

    let seven = git_seven("deploy.yaml", &old, &new);
    let mut args = vec!["git-diff", "--no-color"];
    args.extend(seven.iter().map(String::as_str));
    let out = run_raw(&args);

    let stdout = String::from_utf8(out.stdout).unwrap();
    assert_eq!(out.status.code(), Some(0), "stdout: {stdout}");
    assert!(
        stdout.contains("~ replicas: 3 \u{2192} 5"),
        "stdout: {stdout}"
    );
}

#[test]
fn git_diff_prints_the_path_as_a_header() {
    // git prints nothing of its own around an external driver's output, so a
    // diff touching several files would otherwise be unattributable.
    let dir = tempfile_dir();
    let old = write_temp(&dir, "old.json", r#"{"replicas": 3}"#);
    let new = write_temp(&dir, "new.json", r#"{"replicas": 5}"#);

    let seven = git_seven("deploy/app.json", &old, &new);
    let mut args = vec!["git-diff", "--no-color"];
    args.extend(seven.iter().map(String::as_str));
    let out = run_raw(&args);

    let stdout = String::from_utf8(out.stdout).unwrap();
    assert!(stdout.contains("deploy/app.json"), "stdout: {stdout}");
}

#[test]
fn git_diff_reports_an_added_file_entry_by_entry() {
    let dir = tempfile_dir();
    let new = write_temp(&dir, "new.json", r#"{"replicas": 5}"#);
    let dev_null = std::path::Path::new("/dev/null").to_path_buf();

    let seven = git_seven("deploy.json", &dev_null, &new);
    let mut args = vec!["git-diff", "--no-color"];
    args.extend(seven.iter().map(String::as_str));
    let out = run_raw(&args);

    let stdout = String::from_utf8(out.stdout).unwrap();
    assert!(stdout.contains("+ replicas: 5"), "stdout: {stdout}");
}

#[test]
fn normalize_ignores_key_order() {
    // The point of textconv: two files that differ only in key order have to
    // normalize to byte-identical text, or git still shows a diff.
    let dir = tempfile_dir();
    let a = write_temp(&dir, "a.json", r#"{"b": 2, "a": 1}"#);
    let b = write_temp(&dir, "b.json", r#"{"a": 1, "b": 2}"#);

    let first = run_raw(&["normalize", &a.display().to_string()]);
    let second = run_raw(&["normalize", &b.display().to_string()]);

    assert_eq!(first.status.code(), Some(0));
    assert_eq!(
        String::from_utf8(first.stdout).unwrap(),
        String::from_utf8(second.stdout).unwrap()
    );
}

#[test]
fn normalize_keeps_the_source_format() {
    // A YAML file has to normalize to YAML: git line-diffs the two outputs,
    // and rendering them as JSON would make every YAML diff unreadable.
    let dir = tempfile_dir();
    let file = write_temp(&dir, "deploy.yaml", "replicas: 3\nimage: app\n");

    let out = run_raw(&["normalize", &file.display().to_string()]);

    let stdout = String::from_utf8(out.stdout).unwrap();
    assert!(stdout.contains("replicas: 3"), "stdout: {stdout}");
    assert!(!stdout.contains('{'), "expected YAML, got: {stdout}");
}

#[test]
fn normalize_of_an_empty_file_prints_nothing() {
    let dir = tempfile_dir();
    let file = write_temp(&dir, "empty.json", "");

    let out = run_raw(&["normalize", &file.display().to_string()]);

    assert_eq!(out.status.code(), Some(0));
    assert!(String::from_utf8(out.stdout).unwrap().trim().is_empty());
}

#[test]
fn git_diff_survives_an_unparseable_file() {
    // A config is routinely invalid mid-edit. A diff driver that exits
    // non-zero makes git abort the whole diff ("external diff died"), hiding
    // every remaining file, so a parse failure has to stay a success.
    let dir = tempfile_dir();
    let old = write_temp(&dir, "old.json", r#"{"replicas": 3}"#);
    let new = write_temp(&dir, "new.json", r#"{"replicas": "#);

    let seven = git_seven("deploy.json", &old, &new);
    let mut args = vec!["git-diff", "--no-color"];
    args.extend(seven.iter().map(String::as_str));
    let out = run_raw(&args);

    let stdout = String::from_utf8(out.stdout).unwrap();
    assert_eq!(out.status.code(), Some(0), "stdout: {stdout}");
    assert!(stdout.contains("deploy.json"), "stdout: {stdout}");
    assert!(stdout.contains("--no-ext-diff"), "stdout: {stdout}");
}

#[test]
fn git_diff_survives_an_unknown_format() {
    let dir = tempfile_dir();
    let old = write_temp(&dir, "old.conf", "one\n");
    let new = write_temp(&dir, "new.conf", "two\n");

    let seven = git_seven("app.conf", &old, &new);
    let mut args = vec!["git-diff", "--no-color"];
    args.extend(seven.iter().map(String::as_str));
    let out = run_raw(&args);

    assert_eq!(out.status.code(), Some(0));
}

#[test]
fn normalize_passes_an_unparseable_file_through_unchanged() {
    // As textconv, normalize feeds git the text it will line-diff. Failing
    // would break `git log -p`; passing the bytes through degrades to the
    // ordinary diff the user would have got anyway.
    let dir = tempfile_dir();
    let raw = "{\"replicas\": \n";
    let file = write_temp(&dir, "broken.json", raw);

    let out = run_raw(&["normalize", &file.display().to_string()]);

    assert_eq!(out.status.code(), Some(0));
    assert_eq!(String::from_utf8(out.stdout).unwrap(), raw);
}

#[test]
fn normalize_passes_an_unknown_format_through_unchanged() {
    let dir = tempfile_dir();
    let raw = "just some text\n";
    let file = write_temp(&dir, "app.conf", raw);

    let out = run_raw(&["normalize", &file.display().to_string()]);

    assert_eq!(out.status.code(), Some(0));
    assert_eq!(String::from_utf8(out.stdout).unwrap(), raw);
}

#[test]
fn normalize_passes_a_non_utf8_file_through_unchanged() {
    // Reading the fallback as text silently yields an empty string for a file
    // in any other encoding, and two empty sides make git report no change at
    // all — the file goes invisible in `git log -p`. Copy bytes instead.
    let dir = tempfile_dir();
    let raw: &[u8] = b"{\"name\": \"\xcf\xf0\xe8\xe2\xe5\xf2\", \"n\": 1}\n";
    let path = dir.join("cp1251.json");
    std::fs::write(&path, raw).unwrap();

    let out = run_raw(&["normalize", &path.display().to_string()]);

    assert_eq!(out.status.code(), Some(0));
    assert_eq!(out.stdout, raw);
}

/// `kubectl diff` writes one YAML file per object into a LIVE and a MERGED
/// directory and runs `$KUBECTL_EXTERNAL_DIFF <live-dir> <merged-dir>`.
fn kubectl_dirs() -> (std::path::PathBuf, std::path::PathBuf) {
    let root = tempfile_dir();
    let live = root.join("LIVE-1");
    let merged = root.join("MERGED-1");
    std::fs::create_dir_all(&live).unwrap();
    std::fs::create_dir_all(&merged).unwrap();
    (live, merged)
}

#[test]
fn directories_are_compared_file_by_file_under_each_name() {
    // kubectl names the files group.version.Kind.namespace.name, with no
    // format extension, and always writes YAML.
    let (live, merged) = kubectl_dirs();
    let name = "apps.v1.Deployment.default.api";
    write_temp(&live, name, "spec:\n  replicas: 3\n");
    write_temp(&merged, name, "spec:\n  replicas: 5\n");

    let out = run(&[&live, &merged], &[]);

    let stdout = String::from_utf8(out.stdout).unwrap();
    assert_eq!(out.status.code(), Some(1), "stdout: {stdout}");
    assert!(stdout.contains(name), "stdout: {stdout}");
    assert!(
        stdout.contains("~ spec.replicas: 3 \u{2192} 5"),
        "stdout: {stdout}"
    );
}

#[test]
fn directories_print_nothing_for_files_that_did_not_change() {
    let (live, merged) = kubectl_dirs();
    // Same data, different layout: not a change, so not worth a header.
    write_temp(&live, "v1.Service.default.api", "spec:\n  ports: [80]\n");
    write_temp(&merged, "v1.Service.default.api", "spec: {ports: [80]}\n");
    write_temp(
        &live,
        "apps.v1.Deployment.default.api",
        "spec:\n  replicas: 3\n",
    );
    write_temp(
        &merged,
        "apps.v1.Deployment.default.api",
        "spec:\n  replicas: 5\n",
    );

    let out = run(&[&live, &merged], &[]);

    let stdout = String::from_utf8(out.stdout).unwrap();
    assert!(!stdout.contains("Service"), "stdout: {stdout}");
    assert!(stdout.contains("Deployment"), "stdout: {stdout}");
}

#[test]
fn directories_exit_zero_when_every_file_matches() {
    let (live, merged) = kubectl_dirs();
    write_temp(
        &live,
        "v1.ConfigMap.default.cfg",
        "data:\n  a: \"1\"\n  b: \"2\"\n",
    );
    write_temp(
        &merged,
        "v1.ConfigMap.default.cfg",
        "data:\n  b: \"2\"\n  a: \"1\"\n",
    );

    let out = run(&[&live, &merged], &[]);

    assert_eq!(out.status.code(), Some(0), "{:?}", out);
}

#[test]
fn directories_report_a_new_object_entry_by_entry() {
    // An object that is not in the cluster yet goes to LIVE as an empty file.
    let (live, merged) = kubectl_dirs();
    write_temp(&live, "v1.ConfigMap.default.cfg", "");
    write_temp(&merged, "v1.ConfigMap.default.cfg", "data:\n  a: \"1\"\n");

    let out = run(&[&live, &merged], &[]);

    let stdout = String::from_utf8(out.stdout).unwrap();
    assert_eq!(out.status.code(), Some(1), "stdout: {stdout}");
    assert!(stdout.contains("+ data: {\"a\":\"1\"}"), "stdout: {stdout}");
}

#[test]
fn directories_report_a_file_present_on_one_side_only() {
    let (live, merged) = kubectl_dirs();
    write_temp(&live, "old.yaml", "replicas: 3\n");
    write_temp(&merged, "new.yaml", "replicas: 5\n");

    let out = run(&[&live, &merged], &[]);

    let stdout = String::from_utf8(out.stdout).unwrap();
    assert_eq!(out.status.code(), Some(1), "stdout: {stdout}");
    assert!(stdout.contains("- replicas: 3"), "stdout: {stdout}");
    assert!(stdout.contains("+ replicas: 5"), "stdout: {stdout}");
}

#[test]
fn directories_match_list_items_by_key() {
    let (live, merged) = kubectl_dirs();
    let name = "apps.v1.Deployment.default.api";
    write_temp(
        &live,
        name,
        "containers:\n- name: api\n  image: app:1\n- name: sidecar\n  image: envoy\n",
    );
    write_temp(
        &merged,
        name,
        "containers:\n- name: sidecar\n  image: envoy\n- name: api\n  image: app:1\n",
    );

    let out = run(&[&live, &merged], &["--key", "name"]);

    assert_eq!(out.status.code(), Some(0), "{:?}", out);
}

#[test]
fn directories_take_the_format_from_a_known_extension() {
    // Not every directory comes from kubectl: a known extension still decides
    // the format. Read as YAML, this TOML would be one opaque string.
    let (live, merged) = kubectl_dirs();
    write_temp(&live, "app.toml", "replicas = 3\n");
    write_temp(&merged, "app.toml", "replicas = 5\n");

    let out = run(&[&live, &merged], &[]);

    let stdout = String::from_utf8(out.stdout).unwrap();
    assert!(
        stdout.contains("~ replicas: 3 \u{2192} 5"),
        "stdout: {stdout}"
    );
}

#[test]
fn directories_apply_fail_on_across_all_files() {
    let (live, merged) = kubectl_dirs();
    write_temp(&live, "a", "metadata:\n  labels:\n    team: x\n");
    write_temp(&merged, "a", "metadata:\n  labels:\n    team: y\n");
    write_temp(&live, "b", "spec:\n  replicas: 3\n");
    write_temp(&merged, "b", "spec:\n  replicas: 5\n");

    let pass = run(&[&live, &merged], &["--fail-on", "spec.template"]);
    let fail = run(&[&live, &merged], &["--fail-on", "spec.replicas"]);

    assert_eq!(pass.status.code(), Some(0), "{:?}", pass);
    assert_eq!(fail.status.code(), Some(1), "{:?}", fail);
}

#[test]
fn a_directory_cannot_be_compared_with_a_file() {
    let (live, merged) = kubectl_dirs();
    let file = write_temp(&merged, "x.yaml", "a: 1\n");

    let out = run(&[&live, &file], &[]);

    let stderr = String::from_utf8(out.stderr).unwrap();
    assert_eq!(out.status.code(), Some(2), "stderr: {stderr}");
    assert!(
        stderr.contains("a directory can only be compared with a directory"),
        "stderr: {stderr}"
    );
}

#[test]
fn directories_are_compared_as_text_only() {
    // One JSON document per file would not add up to valid JSON.
    let (live, merged) = kubectl_dirs();
    write_temp(&live, "a.yaml", "replicas: 3\n");
    write_temp(&merged, "a.yaml", "replicas: 5\n");

    let out = run(&[&live, &merged], &["--output", "json"]);

    let stderr = String::from_utf8(out.stderr).unwrap();
    assert_eq!(out.status.code(), Some(2), "stderr: {stderr}");
    assert!(stderr.contains("--output text"), "stderr: {stderr}");
}

#[test]
fn ignore_leaves_matching_changes_out() {
    let dir = tempfile_dir();
    let old = write_temp(
        &dir,
        "old.yaml",
        "metadata:\n  generation: 1\nspec:\n  replicas: 3\n",
    );
    let new = write_temp(
        &dir,
        "new.yaml",
        "metadata:\n  generation: 2\nspec:\n  replicas: 5\n",
    );

    let out = run(&[&old, &new], &["--ignore", "metadata.generation"]);

    let stdout = String::from_utf8(out.stdout).unwrap();
    assert_eq!(out.status.code(), Some(1), "stdout: {stdout}");
    assert!(!stdout.contains("generation"), "stdout: {stdout}");
    assert!(stdout.contains("1 change "), "stdout: {stdout}");
}

#[test]
fn ignore_of_every_change_exits_zero() {
    // A prefix covers everything under it, including annotation keys that
    // contain dots and slashes themselves.
    let dir = tempfile_dir();
    let old = write_temp(
        &dir,
        "old.yaml",
        "metadata:\n  annotations:\n    kubectl.kubernetes.io/last-applied-configuration: a\n",
    );
    let new = write_temp(
        &dir,
        "new.yaml",
        "metadata:\n  annotations:\n    kubectl.kubernetes.io/last-applied-configuration: b\n",
    );

    let out = run(&[&old, &new], &["--ignore", "metadata.annotations"]);

    assert_eq!(out.status.code(), Some(0), "{:?}", out);
}

#[test]
fn ignore_is_read_from_the_environment() {
    // kubectl drops KUBECTL_EXTERNAL_DIFF arguments that contain a dot, so
    // the environment is the only way to pass a path pattern through it.
    let (live, merged) = kubectl_dirs();
    write_temp(&live, "a", "metadata:\n  generation: 1\n");
    write_temp(&merged, "a", "metadata:\n  generation: 2\n");

    let out = bin()
        .arg(&live)
        .arg(&merged)
        .arg("--no-color")
        .env("DATADIFF_IGNORE", "metadata.generation")
        .output()
        .unwrap();

    assert_eq!(out.status.code(), Some(0), "{:?}", out);
}

/// A `kubectl-datadiff` symlink to the binary, as krew installs it, next to a
/// fake `kubectl` on PATH. The fake records its arguments and the variables
/// datadiff reads, then does what `kubectl diff` does: runs
/// `$KUBECTL_EXTERNAL_DIFF` (split on spaces) on a LIVE and a MERGED
/// directory and exits with its status.
#[cfg(unix)]
struct KubectlPlugin {
    root: std::path::PathBuf,
    live: std::path::PathBuf,
    merged: std::path::PathBuf,
}

#[cfg(unix)]
impl KubectlPlugin {
    fn new() -> Self {
        Self::with_binary_dir("bin")
    }

    /// `bin_dir` holds the plugin; a name with a space in it checks the path
    /// that kubectl cannot take in one piece.
    fn with_binary_dir(bin_dir: &str) -> Self {
        use std::os::unix::fs::PermissionsExt;
        let root = tempfile_dir();
        let (live, merged) = (root.join("LIVE-1"), root.join("MERGED-1"));
        for dir in [&live, &merged, &root.join("fake"), &root.join(bin_dir)] {
            std::fs::create_dir_all(dir).unwrap();
        }
        let kubectl = write_temp(
            &root.join("fake"),
            "kubectl",
            "#!/bin/sh\n\
             printf '%s\\n' \"$@\" > \"$FAKE_LOG/args\"\n\
             env | grep -E '^(DATADIFF_|KUBECTL_EXTERNAL_DIFF=)' | sort > \"$FAKE_LOG/env\"\n\
             $KUBECTL_EXTERNAL_DIFF \"$FAKE_LIVE\" \"$FAKE_MERGED\"\n",
        );
        std::fs::set_permissions(&kubectl, std::fs::Permissions::from_mode(0o755)).unwrap();
        let plugin = root.join(bin_dir).join("kubectl-datadiff");
        if bin_dir.contains(' ') {
            // A hard link, not a symlink: current_exe() resolves a symlink on
            // Linux, which would hide the space. Not a copy either: writing
            // the copy leaves a write handle that a test forking on another
            // thread can inherit for a moment, and running the copy then
            // fails with "Text file busy". A copy is the fallback only where
            // a link cannot cross filesystems.
            let binary = env!("CARGO_BIN_EXE_datadiff");
            if std::fs::hard_link(binary, &plugin).is_err() {
                std::fs::copy(binary, &plugin).unwrap();
            }
        } else {
            std::os::unix::fs::symlink(env!("CARGO_BIN_EXE_datadiff"), &plugin).unwrap();
        }
        KubectlPlugin { root, live, merged }
    }

    fn command(&self, bin_dir: &str) -> Command {
        let mut cmd = Command::new(self.root.join(bin_dir).join("kubectl-datadiff"));
        let path = std::env::join_paths(
            std::iter::once(self.root.join("fake"))
                .chain(std::env::split_paths(&std::env::var_os("PATH").unwrap())),
        )
        .unwrap();
        cmd.env("PATH", path)
            .env("FAKE_LOG", &self.root)
            .env("FAKE_LIVE", &self.live)
            .env("FAKE_MERGED", &self.merged)
            .env_remove("DATADIFF_KEY")
            .env_remove("DATADIFF_IGNORE");
        cmd
    }

    fn run(&self, args: &[&str]) -> Output {
        self.command("bin").args(args).output().unwrap()
    }

    fn recorded(&self, what: &str) -> String {
        std::fs::read_to_string(self.root.join(what)).unwrap()
    }

    /// A Deployment whose containers swap places while one image changes.
    fn write_deployment(&self) {
        let deployment = |first: &str, second: &str| {
            format!("spec:\n  template:\n    spec:\n      containers:\n      - {first}\n      - {second}\n")
        };
        let name = "apps.v1.Deployment.default.api";
        let api = |tag: &str| format!("{{name: api, image: \"nginx:{tag}\"}}");
        let sidecar = "{name: sidecar, image: \"envoy:1.30\"}";
        write_temp(&self.live, name, &deployment(&api("1.27"), sidecar));
        write_temp(&self.merged, name, &deployment(sidecar, &api("1.28")));
    }
}

#[test]
#[cfg(unix)]
fn kubectl_plugin_sends_datadiff_options_through_the_environment() {
    let plugin = KubectlPlugin::new();

    let out = plugin.run(&[
        "-f",
        "deploy.yaml",
        "--key",
        "name",
        "--ignore",
        "metadata.generation",
        "--ignore=metadata.annotations",
        "-n",
        "prod",
        "--no-color",
    ]);

    assert_eq!(out.status.code(), Some(0), "{out:?}");
    // Only kubectl's own arguments reach kubectl, in their order.
    assert_eq!(plugin.recorded("args"), "diff\n-f\ndeploy.yaml\n-n\nprod\n");
    let env = plugin.recorded("env");
    assert!(env.contains("DATADIFF_KEY=name\n"), "env: {env}");
    assert!(
        env.contains("DATADIFF_IGNORE=metadata.generation,metadata.annotations\n"),
        "env: {env}"
    );
    assert!(env.contains("DATADIFF_NO_COLOR=true\n"), "env: {env}");
}

#[test]
#[cfg(unix)]
fn kubectl_plugin_shows_what_changed_and_passes_the_exit_code_on() {
    let plugin = KubectlPlugin::new();
    plugin.write_deployment();

    let out = plugin.run(&["-f", "deploy.yaml", "--key", "name", "--no-color"]);

    let stdout = String::from_utf8(out.stdout).unwrap();
    assert_eq!(out.status.code(), Some(1), "stdout: {stdout}");
    assert!(
        stdout.contains(
            "~ spec.template.spec.containers[name=api].image: \"nginx:1.27\" \u{2192} \"nginx:1.28\""
        ),
        "stdout: {stdout}"
    );
    assert!(stdout.contains("1 change"), "stdout: {stdout}");
}

#[test]
#[cfg(unix)]
fn kubectl_plugin_exits_zero_when_nothing_changed() {
    let plugin = KubectlPlugin::new();
    let name = "v1.ConfigMap.default.cfg";
    write_temp(&plugin.live, name, "data:\n  a: \"1\"\n  b: \"2\"\n");
    write_temp(&plugin.merged, name, "data: {b: \"2\", a: \"1\"}\n");

    let out = plugin.run(&["-f", "cfg.yaml", "--no-color"]);

    assert_eq!(out.status.code(), Some(0), "{out:?}");
    assert!(out.stdout.is_empty(), "{out:?}");
}

#[test]
#[cfg(unix)]
fn kubectl_plugin_applies_fail_on_that_kubectl_would_drop() {
    // `--fail-on spec.replicas` written into KUBECTL_EXTERNAL_DIFF loses its
    // value to kubectl's argument filter; through the plugin it works.
    let plugin = KubectlPlugin::new();
    plugin.write_deployment();

    let out = plugin.run(&["--key", "name", "--fail-on", "spec.replicas", "--no-color"]);

    let stdout = String::from_utf8(out.stdout).unwrap();
    assert_eq!(out.status.code(), Some(0), "stdout: {stdout}");
    assert!(stdout.contains("nginx:1.28"), "stdout: {stdout}");
}

#[test]
#[cfg(unix)]
fn kubectl_plugin_works_from_a_path_with_a_space() {
    let dir = "krew store";
    let plugin = KubectlPlugin::with_binary_dir(dir);
    plugin.write_deployment();

    let out = plugin
        .command(dir)
        .args(["--key", "name", "--no-color"])
        .output()
        .unwrap();

    let stdout = String::from_utf8(out.stdout).unwrap();
    let stderr = String::from_utf8(out.stderr).unwrap();
    assert_eq!(
        out.status.code(),
        Some(1),
        "stdout: {stdout}\nstderr: {stderr}"
    );
    assert!(stdout.contains("nginx:1.28"), "stdout: {stdout}");
}

#[test]
#[cfg(unix)]
fn kubectl_plugin_says_when_kubectl_is_missing() {
    let plugin = KubectlPlugin::new();

    let out = plugin
        .command("bin")
        .env("PATH", plugin.root.join("LIVE-1"))
        .output()
        .unwrap();

    let stderr = String::from_utf8(out.stderr).unwrap();
    assert_eq!(out.status.code(), Some(2), "stderr: {stderr}");
    assert!(stderr.contains("cannot run kubectl"), "stderr: {stderr}");
}

#[test]
#[cfg(unix)]
fn kubectl_plugin_prints_its_own_help() {
    let plugin = KubectlPlugin::new();

    let out = plugin.run(&["-f", "deploy.yaml", "--help"]);

    let stdout = String::from_utf8(out.stdout).unwrap();
    assert_eq!(out.status.code(), Some(0), "stdout: {stdout}");
    assert!(
        stdout.contains("Usage: kubectl datadiff"),
        "stdout: {stdout}"
    );
    assert!(!plugin.root.join("args").exists(), "kubectl was run");
}

#[test]
#[cfg(unix)]
fn kubectl_plugin_rejects_an_unknown_format_before_running_kubectl() {
    let plugin = KubectlPlugin::new();

    let out = plugin.run(&["--format", "yml"]);

    let stderr = String::from_utf8(out.stderr).unwrap();
    assert_eq!(out.status.code(), Some(2), "stderr: {stderr}");
    assert!(
        stderr.contains("unknown --format 'yml'"),
        "stderr: {stderr}"
    );
    assert!(!plugin.root.join("args").exists(), "kubectl was run");
}

mod datadiff_test_support {
    /// Tests run in parallel and write files with the same names, so each one
    /// needs a directory of its own. The clock alone is not enough: on macOS
    /// two tests starting together read the same nanosecond, land in the same
    /// directory and overwrite each other's input, which fails whichever test
    /// loses the race.
    static NEXT_ID: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

    pub fn tempfile_dir() -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "datadiff-test-{}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos(),
            NEXT_ID.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }
}
