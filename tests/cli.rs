use std::{
    fs,
    path::PathBuf,
    process::{Command, Output},
    sync::atomic::{AtomicU64, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};

static NEXT_VAULT: AtomicU64 = AtomicU64::new(0);

struct Vault(PathBuf);

impl Vault {
    fn new() -> Self {
        let id = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let sequence = NEXT_VAULT.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("mdui-{}-{id}-{sequence}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        Self(dir)
    }

    fn note(&self, name: &str, source: &str) {
        let path = self.0.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, source).unwrap();
    }

    fn run(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_mdui"))
            .current_dir(&self.0)
            .args(args)
            .output()
            .unwrap()
    }
}

impl Drop for Vault {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn workspace_search_finds_notes_and_reports_line_numbers() {
    let vault = Vault::new();
    vault.note("home.md", "# Home\n\nA needle here.\n");
    vault.note("nested/other.md", "No match.\n");
    vault.note(".hidden/secret.md", "needle\n");
    let out = vault.run(&["search", "NEEDLE"]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(
        String::from_utf8(out.stdout).unwrap(),
        "home.md:3:A needle here.\n"
    );
}

fn successful(out: Output) -> String {
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap().replace("\r\n", "\n")
}

#[test]
fn backlinks_resolve_relative_wiki_and_encoded_markdown_links() {
    let vault = Vault::new();
    vault.note("notes/With Space.md", "# Heading\n");
    vault.note("home.md", "[[notes/With Space#Heading|Wiki]]\n");
    vault.note("notes/other.md", "[Markdown](With%20Space.md#heading)\n");
    vault.note("ignored.md", "`[[notes/With Space]]`\n");
    let text = successful(vault.run(&["backlinks", "notes/With Space.md"]));
    assert_eq!(text.replace('\\', "/"), "home.md\nnotes/other.md\n");
    let graph = successful(vault.run(&["graph"]));
    assert!(graph.contains("flowchart TD"));
    assert_eq!(graph.matches(" --> ").count(), 2);
}

#[test]
fn note_capture_task_editing_annotations_and_property_filters_are_portable() {
    let vault = Vault::new();
    vault.note(
        "template.md",
        "---\nstatus: draft\ntags: [work, writing]\n---\n\n- [ ] Review\n",
    );
    successful(vault.run(&[
        "new",
        "draft.md",
        "--template",
        "template.md",
        "--text",
        "Captured",
    ]));
    successful(vault.run(&["task", "draft.md", "6"]));
    successful(vault.run(&["annotate", "draft.md", "7", "Add context"]));
    assert!(!vault.run(&["new", "draft.md"]).status.success());
    let source = fs::read_to_string(vault.0.join("draft.md")).unwrap();
    assert!(source.contains("- [x] Review\nCaptured\n"));
    assert!(source.contains("> **Annotation on line 7**\n> Captured\n>\n> Add context"));
    assert_eq!(
        successful(vault.run(&["list", "--tag", "work", "--property", "status=draft"])),
        "draft.md\ntemplate.md\n"
    );
    assert!(successful(vault.run(&["properties", "draft"])).contains("status: draft"));
}

#[test]
fn rename_updates_links_and_keeps_link_text_titles_and_code() {
    let vault = Vault::new();
    vault.note("old.md", "# Section\n");
    vault.note(
        "sub/ref.md",
        concat!(
            "[[old#Section|wiki label]]\n",
            "[in line](../old.md#section \"kept title\")\n",
            "[reference][ref]\n\n",
            "[ref]: ../old.md \"reference title\"\n\n",
            "`[[old]]`\n",
        ),
    );
    successful(vault.run(&["rename", "old.md", "new note.md"]));
    assert!(!vault.0.join("old.md").exists());
    assert!(vault.0.join("new note.md").exists());
    let source = fs::read_to_string(vault.0.join("sub/ref.md")).unwrap();
    assert!(
        source.contains("[[../new note.md#Section|wiki label]]"),
        "{source}"
    );
    assert!(source.contains("[in line](../new%20note.md#section \"kept title\")"));
    assert!(source.contains("[ref]: ../new%20note.md \"reference title\""));
    assert!(source.contains("`[[old]]`"));
    assert_eq!(
        successful(vault.run(&["backlinks", "new note.md"])).replace('\\', "/"),
        "sub/ref.md\n"
    );
}

#[test]
fn export_expands_note_embeds_and_escapes_untrusted_html() {
    let vault = Vault::new();
    vault.note("embedded.md", "Embedded **text**\n");
    vault.note(
        "home.md",
        "# Home\n\n![[embedded]]\n\n<script>alert(1)</script>\n\n[x](javascript:alert%281%29)\n",
    );
    let plain = successful(vault.run(&["export", "home"]));
    assert!(plain.contains("Embedded text"), "{plain}");
    assert!(successful(vault.run(&["--plain", "home.md"])).contains("Embedded text"));
    let html = successful(vault.run(&["export", "home", "--html"]));
    assert!(html.contains("<h1>Home</h1>"));
    assert!(html.contains("&lt;script&gt;"));
    assert!(!html.contains("href=\"javascript:"));
}

#[test]
fn directory_listing_and_tree_preserve_workspace_paths() {
    let vault = Vault::new();
    vault.note("home.md", "# Home\n");
    vault.note("nested/a.md", "# Nested\n");
    vault.note("nested/deep/b.md", "# Deep\n");
    assert_eq!(
        successful(vault.run(&["."])).replace('\\', "/"),
        "home.md\nnested/a.md\nnested/deep/b.md\n"
    );
    assert_eq!(
        successful(vault.run(&["tree"])),
        "home.md\nnested/\n  a.md\n  deep/\n    b.md\n"
    );
}

#[cfg(unix)]
#[test]
fn named_plugin_receives_workspace_root_and_arguments() {
    use std::os::unix::fs::PermissionsExt;
    let vault = Vault::new();
    let path = vault.0.join("mdui-plugin-example");
    fs::write(&path, "#!/bin/sh\nprintf '%s\\n' \"$MDUI_ROOT\" \"$1\"\n").unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_mdui"))
        .env("PATH", &vault.0)
        .current_dir(&vault.0)
        .args(["plugin", "example", "--", "test value"])
        .output()
        .unwrap();
    assert_eq!(
        successful(out),
        format!(
            "{}\ntest value\n",
            vault.0.canonicalize().unwrap().display()
        )
    );
    assert!(!vault.run(&["plugin", "../example"]).status.success());
}

#[test]
fn sync_uses_configured_git_upstream_and_pushes_committed_notes() {
    let vault = Vault::new();
    let remote = Vault::new();
    let git = |directory: &std::path::Path, args: &[&str]| {
        successful(
            Command::new("git")
                .current_dir(directory)
                .env("GIT_CONFIG_NOSYSTEM", "1")
                .env("GIT_CONFIG_GLOBAL", directory.join(".absent-gitconfig"))
                .args(args)
                .output()
                .unwrap(),
        )
    };
    let upstream = remote.0.to_str().unwrap();
    git(&remote.0, &["init", "--bare"]);
    git(&vault.0, &["init", "-b", "main"]);
    git(&vault.0, &["config", "user.email", "test@example.invalid"]);
    git(&vault.0, &["config", "user.name", "mdui test"]);
    git(&vault.0, &["config", "commit.gpgsign", "false"]);
    git(&vault.0, &["remote", "add", "origin", upstream]);
    vault.note("note.md", "Original\n");
    git(&vault.0, &["add", "note.md"]);
    git(&vault.0, &["commit", "-m", "Initial"]);
    git(&vault.0, &["push", "-u", "origin", "main"]);
    vault.note("note.md", "Updated\n");
    git(&vault.0, &["commit", "-am", "Update"]);
    let out = Command::new(env!("CARGO_BIN_EXE_mdui"))
        .current_dir(&vault.0)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", vault.0.join(".absent-gitconfig"))
        .arg("sync")
        .output()
        .unwrap();
    successful(out);
    assert_eq!(git(&remote.0, &["show", "main:note.md"]), "Updated\n");
}
