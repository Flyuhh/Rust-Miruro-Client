// Runs inside the site. Reports the colour at the very top of the page so the
// title bar can match it. "rgb r g b" is the only message the app accepts.
(() => {
  let last = "";
  const report = () => {
    if (!document.body || document.fullscreenElement) return;
    // The topmost solid colour; see-through layers such as dialog backdrops are skipped.
    for (const element of document.elementsFromPoint(innerWidth / 2, 2)) {
      const color = getComputedStyle(element).backgroundColor;
      const rgb = /^rgb\((\d+), (\d+), (\d+)\)$/.exec(color);
      if (!rgb) continue;
      const message = `rgb ${rgb[1]} ${rgb[2]} ${rgb[3]}`;
      if (message !== last) window.ipc.postMessage((last = message));
      return;
    }
  };
  // Theme switches change attributes on <html>; the timer covers everything else.
  addEventListener("DOMContentLoaded", () => {
    report();
    new MutationObserver(report).observe(document.documentElement, { attributes: true });
  });
  setInterval(report, 500);
})();
