// Only a worker of the extension has an address that no page can pretend to have.
chrome.runtime.onMessage.addListener((text, sender, done) => {
  // Kammil listens only while it may read the text around the field.
  fetch("http://127.0.0.1:41877/", {
    method: "POST",
    body: JSON.stringify({ title: sender.tab?.title ?? "", text }),
  }).catch(() => {}).finally(done);
  return true;
});
