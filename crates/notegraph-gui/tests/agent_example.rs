//! The worked example of `docs/AGENT_NOTES.md` end to end: its reply
//! script, run with this build's `notegraph` on the user's file, gives the
//! notes, links, colors and group of the example's result file (only
//! where `--near` and `group add` place the notes may differ).

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::Command;

use notegraph_core::{grid, Canvas, Document};

/// Each note by title: its kind, color and text (a log note's default
/// contents and whether it is executable).
fn notes(doc: &Document) -> BTreeSet<String> {
    doc.pages()
        .iter()
        .map(|p| {
            let text: Vec<&str> = p.paragraphs().collect();
            let log = p
                .log()
                .map(|l| format!("{:?} {} {}", l.kind, l.input, p.log_executable()));
            format!(
                "{} {:?} {:?} {:?} {:?}",
                p.title(),
                p.color(),
                log,
                p.log_defaults(),
                if p.log().is_some() { vec![] } else { text }
            )
        })
        .collect()
}

/// Each link by its ends' titles and paragraphs, in either order, with
/// its label and color.
fn links(doc: &Document) -> BTreeSet<String> {
    doc.links()
        .iter()
        .map(|link| {
            let mut ends: Vec<String> = link
                .ends
                .iter()
                .map(|end| {
                    let page = doc.page(&end.page).unwrap();
                    let line = doc.line_of(end).unwrap();
                    format!("{}#{:?}", page.title(), page.paragraph_index(line))
                })
                .collect();
            ends.sort();
            format!(
                "{} -- {} [{}] {:?}",
                ends[0], ends[1], link.label, link.color
            )
        })
        .collect()
}

/// Each group's label, color, kind and members' titles.
fn groups(doc: &Document) -> BTreeSet<String> {
    doc.groups()
        .iter()
        .map(|g| {
            let mut members: Vec<String> = grid::notes_in_group(doc, g)
                .iter()
                .map(|id| doc.page(id).unwrap().title().to_owned())
                .collect();
            members.sort();
            format!("{:?} {:?} {:?} {members:?}", g.label, g.color, g.kind)
        })
        .collect()
}

fn load(path: &Path) -> Canvas {
    Canvas::from_json(&std::fs::read_to_string(path).unwrap()).unwrap()
}

#[test]
fn the_example_reply_script_gives_the_example_result() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let examples = root.join("docs/examples");
    let dir = std::env::temp_dir().join(format!("notegraph-example-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("work.canvas");
    std::fs::copy(examples.join("agent-input.canvas"), &file).unwrap();
    let bin = PathBuf::from(env!("CARGO_BIN_EXE_notegraph"));
    let path = format!(
        "{}:{}",
        bin.parent().unwrap().display(),
        std::env::var("PATH").unwrap_or_default()
    );
    let out = Command::new("bash")
        .arg(examples.join("agent-reply.sh"))
        .arg(&file)
        .current_dir(&dir)
        .env("PATH", path)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let got = load(&file);
    let want = load(&examples.join("agent-reply.canvas"));
    assert_eq!(notes(&got.document), notes(&want.document));
    assert_eq!(links(&got.document), links(&want.document));
    assert_eq!(groups(&got.document), groups(&want.document));
    assert_eq!(got.open[0].as_str(), "reply-2", "the reply opens first");
    // Placed notes never share a cell.
    let cells = grid::cells(&got.document);
    let distinct: BTreeSet<_> = cells.values().collect();
    assert_eq!(distinct.len(), cells.len());
    std::fs::remove_dir_all(&dir).unwrap();
}
