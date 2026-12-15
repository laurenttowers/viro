(() => {
  const story = document.querySelector(".story-grid");
  const reel = story?.querySelector(".reel");
  const stages = [...(story?.querySelectorAll(".beat") || [])];
  const caption = story?.querySelector(".scene-index");
  if (!story || !reel || stages.length !== 3 || !caption) return;
  const active = matchMedia("(min-width: 761px) and (prefers-reduced-motion: no-preference)");
  const note = reel.querySelector(".scene-note"), map = reel.querySelector(".scene-map");
  const sat = (x) => Math.min(1, Math.max(0, x));
  const ease = (x) => x * x * (3 - 2 * x);
  let frame = 0;
  function tick() {
    frame = 0;
    if (!active.matches) return;
    const r = story.getBoundingClientRect();
    const p = sat((innerHeight * 0.73 - r.top) / Math.max(260, r.height + innerHeight * 0.24));
    const cut = ease(sat((p - .29) / .19));
    const degree = ease(sat((p - .34) / .36));
    const ends = ease(sat((p - .50) / .19));
    const props = {
      "--note-a": String(1 - cut), "--note-v": cut === 1 ? "hidden" : "visible",
      "--map-a": String(cut), "--map-v": cut === 0 ? "hidden" : "visible",
      "--map-clip": String((1 - cut) * 13) + "%",
      "--draw": String(1 - degree), "--ends": String(ends)
    };
    for (const [k,v] of Object.entries(props)) reel.style.setProperty(k,v);
    note.setAttribute("aria-hidden", cut >= .5 ? "true" : "false");
    map.setAttribute("aria-hidden", cut < .5 ? "true" : "false");
    const n = p < .30 ? 0 : p < .55 ? 1 : 2;
    stages.forEach((s,i) => i === n ? s.setAttribute("aria-current","step") : s.removeAttribute("aria-current"));
    caption.textContent = ["01 / WRITE","02 / FOLLOW","03 / CONNECT"][n];
  }
  function schedule(){if (active.matches && !frame) frame = requestAnimationFrame(tick);}
  function mode(){
    story.classList.toggle("story-motion",active.matches);
    if (active.matches) { schedule(); return; }
    reel.removeAttribute("style");
    note.setAttribute("aria-hidden","true");
    map.removeAttribute("aria-hidden");
    stages.forEach(s => s.removeAttribute("aria-current"));
    caption.textContent = "";
  }
  addEventListener("scroll", schedule, {passive:true});
  addEventListener("resize", schedule, {passive:true});
  active.addEventListener("change",mode);
  mode();
})();
