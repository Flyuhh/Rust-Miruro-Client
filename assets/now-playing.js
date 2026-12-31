// Runs inside the site and its frames. The video lives in a frame from another
// domain, so the frame passes its time up to the page, and the page tells the
// app "watch {...}", or "watch null" when no episode is open.
(() => {
  const readVideo = () => {
    let longest = null;
    for (const video of document.querySelectorAll("video")) {
      const known = Number.isFinite(video.duration) && video.duration > 0;
      if (known && !(longest?.duration >= video.duration)) longest = video;
    }
    return longest && {
      position: longest.currentTime,
      duration: longest.duration,
      paused: longest.paused,
    };
  };

  if (window !== top) {
    setInterval(() => {
      const video = readVideo();
      if (video) top.postMessage({ miruroVideo: video }, "*");
    }, 1000);
    return;
  }

  const frames = new Map();
  addEventListener("message", ({ data, source }) => {
    const video = data?.miruroVideo;
    if (video && source) frames.set(source, video);
  });

  const readPage = () => {
    if (!location.pathname.startsWith("/watch/")) return null;
    const title = document.querySelector("h1")?.innerText.trim();
    if (!title) return null;

    // The longest video is the episode; trailers and ads are shorter.
    let video = readVideo();
    for (const [frame, candidate] of frames) {
      if (frame.closed) frames.delete(frame);
      else if (!(video?.duration >= candidate.duration)) video = candidate;
    }
    if (!video) return null;

    const season = document.querySelector('section[aria-label="Seasons"] a[aria-current="page"]');
    const cover = [...document.images].find((i) => i.alt === title && i.src.includes("/cover/"));
    return {
      title,
      season: season?.title.replace(/^Watch /, "") ?? "",
      episode: new URLSearchParams(location.search).get("ep") ?? "",
      cover: cover?.src ?? "",
      ...video,
    };
  };

  let sent;
  let sentAt = 0;
  // Discord counts the time by itself, so only seeking and stalling matter.
  const jumped = (now) => {
    const elapsed = now.paused ? 0 : (Date.now() - sentAt) / 1000;
    return Math.abs(sent.position + elapsed - now.position) > 3;
  };
  const same = (a, b) =>
    ["title", "season", "episode", "cover", "duration", "paused"].every((k) => a[k] === b[k]);

  setInterval(() => {
    const now = readPage();
    if (now && sent ? same(now, sent) && !jumped(now) : now === sent) return;
    sent = now;
    sentAt = Date.now();
    window.ipc.postMessage(`watch ${JSON.stringify(now)}`);
  }, 1000);
})();
