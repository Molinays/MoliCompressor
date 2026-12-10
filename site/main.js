/* MoliCompressor site: the preset list, the screen tabs and the active section.
   Without JavaScript the page still reads: every screenshot is shown. */

document.documentElement.classList.add("js");

// Presets: same behaviour as the app, one active at a time.
const presets = [...document.querySelectorAll(".preset")];
presets.forEach((button) => {
  button.addEventListener("click", () => {
    presets.forEach((other) => {
      const on = other === button;
      other.classList.toggle("active", on);
      other.setAttribute("aria-pressed", String(on));
    });
    const values = button.dataset.v.split("|");
    document.getElementById("recipeName").textContent = button.querySelector("b").textContent;
    document.querySelectorAll("[data-f]").forEach((field) => {
      field.textContent = values[Number(field.dataset.f)];
    });
    // CRF/CQ goes from 14 to 40 in the app.
    const position = ((Number(values[2]) - 14) / 26) * 100;
    document.getElementById("qualityMark").style.left = `${position}%`;
  });
});

// Screens: queue, console, info.
const tabs = [...document.querySelectorAll("[data-shot]")];
const show = (name) => {
  tabs.forEach((tab) => tab.setAttribute("aria-selected", String(tab.dataset.shot === name)));
  document.querySelectorAll("[data-panel]").forEach((panel) => {
    panel.classList.toggle("on", panel.dataset.panel === name);
  });
};
tabs.forEach((tab) => tab.addEventListener("click", () => show(tab.dataset.shot)));
show("queue");

// Header: mark the section being read. At the end of the page that is always the
// last one, even when it is too short to reach the middle of a tall screen.
const links = [...document.querySelectorAll(".topbar .tabs a")];
const sections = links.map((link) => document.querySelector(link.hash));
const mark = () => {
  const atEnd = window.scrollY + window.innerHeight >= document.documentElement.scrollHeight - 2;
  const current = atEnd
    ? sections.at(-1)
    : sections.filter((section) => section.getBoundingClientRect().top <= window.innerHeight * 0.45).pop();
  links.forEach((link, i) => link.setAttribute("aria-current", String(sections[i] === current)));
};
window.addEventListener("scroll", mark, { passive: true });
window.addEventListener("resize", mark);
mark();
