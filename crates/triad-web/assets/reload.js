// triad-rs-web dev auto-reload (debug builds only). The page's live stream patches
// #triad-build with the server's build id each time it connects. After a restart the stream
// reconnects, the id is new, and the page reloads. No connection of its own.
const build = () => document.getElementById("triad-build")?.textContent;
const seen = build();
new MutationObserver(() => {
  const now = build();
  if (seen && now && now !== seen) location.reload();
}).observe(document.body, { childList: true, characterData: true, subtree: true });
