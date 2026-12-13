document.addEventListener("DOMContentLoaded", start);

function start() {
  const downloads = new Map();
  for (const link of document.querySelectorAll("[data-download]")) {
    downloads.set(link.dataset.download, link.getAttribute("href"));
  }

  const nameFor = { linux: "Linux", windows: "Windows", macos: "macOS", android: "Android" };

  // The footer's year is written into the page too, for a visitor without JavaScript.
  for (const year of document.querySelectorAll("[data-year]")) {
    year.textContent = String(new Date().getFullYear());
  }

  const platform = hostPlatform();
  const primary = document.querySelector("[data-download-label]");

  if (primary) {
    if (platform && downloads.has(platform)) {
      primary.textContent = `Download for ${nameFor[platform]}`;
      primary.setAttribute("href", downloads.get(platform));
    } else {
      // An iPhone or an unknown system: send the visitor to the downloads instead of guessing.
      primary.textContent = "Choose your download";
      primary.setAttribute("href", "#download");
    }
  }

  // The visitor's own system's card is marked.
  const yours = platform && document.querySelector(`.dl [data-download="${platform}"]`);
  yours?.closest(".dl")?.classList.add("is-yours");

  const nav = document.querySelector(".nav");
  const toggle = document.querySelector("[data-nav-toggle]");

  if (nav && toggle) {
    const setOpen = (open) => {
      nav.classList.toggle("is-open", open);
      toggle.setAttribute("aria-expanded", String(open));
      toggle.setAttribute("aria-label", open ? "Close menu" : "Open menu");
    };

    toggle.addEventListener("click", () => setOpen(!nav.classList.contains("is-open")));

    for (const link of nav.querySelectorAll(".nav-links a")) {
      link.addEventListener("click", () => setOpen(false));
    }

    document.addEventListener("keydown", (event) => {
      if (event.key === "Escape" && nav.classList.contains("is-open")) {
        setOpen(false);
        toggle.focus();
      }
    });

    const wide = window.matchMedia("(min-width: 861px)");
    wide.addEventListener("change", (event) => {
      if (event.matches) setOpen(false);
    });
  }
}

function hostPlatform() {
  const platform = navigator.userAgentData?.platform ?? navigator.platform ?? "";
  const agent = navigator.userAgent;
  if (/android/i.test(agent)) return "android";
  if (/mac/i.test(platform)) return "macos";
  if (/win/i.test(platform)) return "windows";
  if (/linux|x11/i.test(platform) && !/android/i.test(agent)) return "linux";
  return null;
}

document.addEventListener("DOMContentLoaded", () => {
  const motion = matchMedia("(prefers-reduced-motion: no-preference)");

  for (const link of document.querySelectorAll(".btn[data-download], .btn[href='#download'], .nav-links a[href$='#download']")) {
    let box;
    link.addEventListener("pointerenter", () => { box = link.getBoundingClientRect(); });
    link.addEventListener("pointermove", event => {
      if (!box || !motion.matches || event.pointerType !== "mouse") return;
      const x = (event.clientX - box.left) / box.width - .5;
      const y = (event.clientY - box.top) / box.height - .5;
      link.style.transform = `translate(${x * 6}%, ${y * 12}%)`;
    });
    const reset = () => { link.style.transform = ""; };
    link.addEventListener("pointerleave", reset);
    motion.addEventListener("change", reset);
  }
});
