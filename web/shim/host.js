// The `notegraphHost` object: the functions the Rust app calls (see
// crates/notegraph-gui/src/web/). Files go to the shim's file system;
// the clipboard and dialogs to the page.

/// Builds the host over file system `vfs`. `page` gives the rest:
/// `{startPath, chooseFile, fatal}`.
export function makeHost(vfs, page) {
  // Errors cross to Rust as strings, `"CODE message"`.
  const guard = (f) => (...args) => {
    try {
      return f(...args);
    } catch (err) {
      throw typeof err === "string" ? err : `EIO ${err?.message ?? err}`;
    }
  };
  return {
    startPath: () => page.startPath ?? undefined,
    log: (message) => console.log(message),
    fatal: (message) => page.fatal(message),

    fsRead: guard((path) => vfs.read(path) ?? undefined),
    fsStat: guard((path) => vfs.stat(path) ?? undefined),
    // `data` is a view of the app's memory: copied before it is kept.
    fsWrite: guard((path, data, createNew) => vfs.write(path, data.slice(), createNew)),
    fsRemove: guard((path) => vfs.remove(path)),
    fsMkdirp: guard((path) => vfs.mkdirp(path)),
    fsRename: guard((from, to) => vfs.rename(from, to)),
    fsChmod: guard((path, mode) => vfs.chmod(path, mode)),
    fsRealpath: (path) => vfs.realpath(path) ?? undefined,

    clipboardRead: () => clipboard.text ?? undefined,
    clipboardWrite: (text) => {
      clipboard.text = text;
      navigator.clipboard?.writeText(text).catch(() => {});
    },

    chooseFile: (title, save, canvasFilter, dir, done) => {
      page.chooseFile({ title, save, canvasFilter, dir }).then(
        (path) => done(path ?? null),
        (err) => done({ error: String(err?.message ?? err) }),
      );
    },
  };
}

/// The text a paste gives the app: what it copied last, or what the
/// browser's paste event held.
export const clipboard = { text: null };

/// Lets Ctrl+V (Cmd+V) paste text copied outside the page. The app reads
/// the clipboard when the key arrives, but a page can only read it from
/// the browser's paste event, which comes after the key. So the key is
/// held back from the app until the paste event has filled `clipboard`,
/// then given to it.
export function catchPastes(canvasOf) {
  let held = null;
  const deliver = () => {
    if (!held) return;
    const { event, timer } = held;
    held = null;
    clearTimeout(timer);
    const canvas = canvasOf();
    if (!canvas) return;
    const init = {
      key: event.key,
      code: event.code,
      ctrlKey: event.ctrlKey,
      metaKey: event.metaKey,
      shiftKey: event.shiftKey,
      altKey: event.altKey,
      bubbles: true,
      cancelable: true,
    };
    canvas.dispatchEvent(new KeyboardEvent("keydown", init));
    canvas.dispatchEvent(new KeyboardEvent("keyup", init));
  };
  window.addEventListener(
    "keydown",
    (event) => {
      if (!event.isTrusted || event.target !== canvasOf()) return;
      if (!(event.ctrlKey || event.metaKey) || event.altKey || event.key.toLowerCase() !== "v") return;
      // Not to the app yet, and not cancelled, so the browser pastes.
      event.stopImmediatePropagation();
      held = { event, timer: setTimeout(deliver, 100) };
    },
    true,
  );
  document.addEventListener("paste", (event) => {
    const text = event.clipboardData?.getData("text/plain");
    if (text) clipboard.text = text;
    event.preventDefault();
    deliver();
  });
}
