// triad-rs-web component gallery, debug builds only. Sizes this example's <iframe> to its
// content so every example shows in full, without an inner scrollbar. CSS cannot size an
// iframe to the document inside it, and the frame and the gallery share an origin, so this is
// the one script the gallery adds. Apps never load it.
const fit = () => {
  if (window.frameElement) window.frameElement.style.height = `${document.documentElement.scrollHeight}px`;
};
new ResizeObserver(fit).observe(document.body);
addEventListener("load", fit);
