// Only a worker of the extension has an address that no page can pretend to have.
chrome.runtime.onMessage.addListener((text, sender, done) => {
  // Kammil listens only while it may read the text around the field.
  fetch("http://127.0.0.1:41877/", {
    method: "POST",
    // Those of other programs on this computer.
    credentials: "omit",
    body: JSON.stringify({ title: sender.tab?.title ?? "", text }),
  }).catch(() => {}).finally(done);
  return true;
});

// Pages that were there before the extension, such as the tabs of the last time,
// do not get the script by themselves.
async function join() {
  for (const { id } of await chrome.tabs.query({})) {
    // Refused by the browser's own pages, and by those that have it already.
    chrome.scripting.executeScript({ target: { tabId: id, allFrames: true }, files: ["read.js"] }).catch(() => {});
  }
}
chrome.runtime.onInstalled.addListener(join);
chrome.runtime.onStartup.addListener(join);
