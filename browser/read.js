// Finds the visible text before the field that has the focus, nearest first.
const LENGTH = 1200;
const PARTS = 4000;
const CLOSED = "nav, button, input, textarea, select, script, style, noscript, template, svg, " +
  "[contenteditable]:not([contenteditable=false]), [aria-hidden=true], [role=navigation], [role=button], " +
  "[role=menu], [role=menubar], [role=tablist], [role=toolbar], [role=textbox]";
const DIALOG = "dialog, [role=dialog], [role=alertdialog], [aria-modal=true]";
const KINDS = ["text", "search", ""];

const isField = (e) => e instanceof HTMLTextAreaElement || e?.isContentEditable ||
  (e instanceof HTMLInputElement && KINDS.includes(e.getAttribute("type")?.toLowerCase() ?? ""));

function focused() {
  let e = document.activeElement;
  while (e?.shadowRoot?.activeElement) e = e.shadowRoot.activeElement;
  if (!isField(e)) return null;
  while (e.isContentEditable && e.parentElement?.isContentEditable) e = e.parentElement;
  return e;
}

function visible(node) {
  if (!node.parentElement?.checkVisibility({ opacityProperty: true, visibilityProperty: true })) return false;
  const range = document.createRange();
  range.selectNodeContents(node);
  const box = range.getBoundingClientRect();
  return box.width > 1 && box.height > 1 && box.bottom > 0 && box.top < innerHeight && box.right > 0 && box.left < innerWidth;
}

function block(node) {
  let e = node.parentElement;
  while (e?.parentElement && getComputedStyle(e).display.startsWith("inline")) e = e.parentElement;
  return e;
}

// Beside the field stand other things than what is being answered, such as the
// list of all chats. A label beside it is not as tall.
function beside(node, field, known) {
  const e = node.parentElement;
  if (!e || e.contains(field)) return false;
  if (!known.has(e)) {
    const box = e.getBoundingClientRect(), own = field.getBoundingClientRect();
    const apart = box.right <= own.left + 2 || box.left >= own.right - 2;
    known.set(e, (apart && box.height >= innerHeight / 2) || beside(e, field, known));
  }
  return known.get(e);
}

// What is behind a window in the page has nothing to do with it. A bar with
// only the field in it is no window.
function layer(start) {
  for (let e = start.parentElement; e; e = e.parentElement) {
    if (e.matches(DIALOG)) return e;
    if (getComputedStyle(e).position === "fixed" && e.getBoundingClientRect().height >= innerHeight / 4) return e;
  }
  return null;
}

// Whether the text goes on in a new line without a space to tell.
function broken(node, next) {
  if (/\s$/.test(node.data) || /^\s/.test(next.data)) return false;
  const box = (n) => {
    const range = document.createRange();
    range.selectNodeContents(n);
    return range.getClientRects();
  };
  const above = box(node), below = box(next);
  return above.length > 0 && below.length > 0 && above[above.length - 1].bottom <= below[0].top + 2;
}

function around(field) {
  const lines = [], known = new Map();
  let last, next, length = 0, parts = 0;
  for (let start = field; start; start = start.getRootNode().host) {
    const window = layer(start);
    const walker = document.createTreeWalker(window ?? start.getRootNode(), NodeFilter.SHOW_TEXT);
    walker.currentNode = start;
    while (length < LENGTH && parts++ < PARTS && walker.previousNode()) {
      const node = walker.currentNode;
      if (!node.data.trim() || node.parentElement?.closest(CLOSED) || !visible(node) || beside(node, start, known)) continue;
      const text = node.data.replace(/\s+/g, " ");
      const home = block(node);
      if (home === last && !broken(node, next)) lines[0] = text + lines[0];
      else lines.unshift(text);
      last = home;
      next = node;
      length += text.length;
    }
    if (window) break;
  }
  return lines.map((line) => line.trim()).filter((line) => /\p{L}/u.test(line)).join("\n").slice(-LENGTH);
}

let told = 0;
function tell() {
  const field = focused();
  told = Date.now();
  // After an update of the extension, the old script has nobody to talk to.
  try { chrome.runtime.sendMessage(field ? around(field) : "").catch(() => {}); } catch {}
}

addEventListener("focusin", tell, true);
addEventListener("focusout", () => setTimeout(() => focused() || tell()), true);
addEventListener("focus", (e) => e.target === window && focused() && tell());
// Something new is begun: an answer may have come since.
addEventListener("input", () => {
  const field = focused();
  const text = field?.value ?? field?.textContent ?? "";
  if (field && text.trim().length <= 1 && Date.now() - told > 2000) tell();
}, true);

// Added to a page that is in use already.
if (focused()) tell();
