// triad-rs-web dev auto-reload (debug builds only). The server sends its build id when the
// stream opens; after a restart the EventSource reconnects, gets a new id, and the page reloads.
let seen = null;
const source = new EventSource("/_triad/web/reload");
source.addEventListener("message", (event) => {
  if (seen !== null && seen !== event.data) location.reload();
  seen = event.data;
});
