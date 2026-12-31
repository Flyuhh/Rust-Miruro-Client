// Runs inside the site and its frames. The site's ads put empty, invisible
// layers over the page to catch a click for a pop-up. The app blocks the pop-up,
// but the layers also keep the mouse from reaching the player, so this lets it
// pass through them. They are put back every few seconds; a style rule covers that.
(() => {
  const layer = 'div[style*="z-index: 2147483647"]';
  const sheet = new CSSStyleSheet();
  sheet.replaceSync(
    `${layer}[style*="pointer-events: none"] > ${layer}:empty { pointer-events: none !important; }`,
  );
  document.adoptedStyleSheets.push(sheet);
})();
