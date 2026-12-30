// Finds the visible text before the field that has the focus, nearest first.
const LENGTH = 1200;
const PARTS = 4000;
const CLOSED = "nav, button, input, textarea, select, script, style, noscript, template, svg, " +
  "[contenteditable]:not([contenteditable=false]), [aria-hidden=true], [role=navigation], [role=button], " +
  "[role=menu], [role=menubar], [role=tablist], [role=toolbar], [role=textbox]";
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

function around(field) {
  const lines = [];
  let last, length = 0, parts = 0;
  for (let start = field; start; start = start.getRootNode().host) {
    const walker = document.createTreeWalker(start.getRootNode(), NodeFilter.SHOW_TEXT);
    walker.currentNode = start;
    while (length < LENGTH && parts++ < PARTS && walker.previousNode()) {
      const node = walker.currentNode;
      if (!node.data.trim() || node.parentElement?.closest(CLOSED) || !visible(node)) continue;
      const text = node.data.replace(/\s+/g, " ");
      const home = block(node);
      if (home === last) lines[0] = text + lines[0];
      else lines.unshift(text);
      last = home;
      length += text.length;
    }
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
