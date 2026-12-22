// Only loaded by the local preview. Compare against what Rust rendered, so
// edits between rendering and the first browser request are detected too.
const rendered = document.currentScript.dataset.revision;

async function checkTheme() {
  try {
    const response = await fetch("/__dev/revision", { cache: "no-store" });
    if (response.ok && (await response.text()) !== rendered) {
      location.reload();
      return;
    }
  } catch {
    // The development process may be restarting. Try again on the next tick.
  }
  setTimeout(checkTheme, 600);
}

setTimeout(checkTheme, 600);
