import { findText, isFindKey } from "./logic.js";

const NO_OUTLINE = "This PDF has no outline. LaTeX adds one when the document uses the hyperref package.";
const isMac = navigator.platform.startsWith("Mac");

const icon = (shape) =>
  `<svg viewBox="0 0 16 16" width="16" height="16" fill="none" stroke="currentColor" stroke-width="1.4" aria-hidden="true">${shape}</svg>`;
const icons = {
  find: icon('<circle cx="7" cy="7" r="4.3"/><path d="m10.2 10.2 3.6 3.6"/>'),
  outline: icon('<path d="M2 4h9M5 8h9M5 12h9"/>'),
  dark: icon('<circle cx="8" cy="8" r="5.6"/><path d="M8 2.4a5.6 5.6 0 0 1 0 11.2z" fill="currentColor"/>'),
  // A text cursor, and an arrow to its place.
  follow: icon('<path d="M2 2.5h4M4 2.5v11M2 13.5h4M8 8h6M11.5 5.5 14 8l-2.5 2.5"/>'),
};

function button(label, content, onclick) {
  const made = document.createElement("button");
  made.title = label;
  made.setAttribute("aria-label", label);
  made.innerHTML = content;
  made.onclick = onclick;
  return made;
}

/**
 * Adds search, outline and dark pages to a page: buttons in `header`, the search bar below it, and the outline beside
 * the PDF. `onDark` hears of the user's choice, and so does `onFollow`; without it there is no button to follow the cursor.
 */
export function connectTools(header, viewer, { onDark, onFollow }) {
  const pages = document.getElementById("pages");
  const tool = (name, label, onclick) => {
    const made = button(label, icons[name], onclick);
    made.dataset.tool = name;
    made.setAttribute("aria-pressed", "false");
    return made;
  };
  const press = (made, on) => made.setAttribute("aria-pressed", String(on));

  const bar = document.createElement("div");
  bar.id = "find";
  bar.hidden = true;
  bar.setAttribute("role", "search");
  const input = document.createElement("input");
  input.type = "text";
  input.placeholder = "Find in PDF";
  input.setAttribute("aria-label", "Find in PDF");
  input.spellcheck = false;
  const count = document.createElement("span");
  count.id = "find-count";
  count.setAttribute("role", "status");
  const next = (back) => viewer.find(input.value, { again: true, back });
  bar.append(
    input,
    count,
    button("Previous match (Shift+Enter)", "‹", () => next(true)),
    button("Next match (Enter)", "›", () => next(false)),
    button("Close (Esc)", "✕", closeFind),
  );
  const findButton = tool("find", `Find (${isMac ? "⌘F" : "Ctrl+F"})`, () => (bar.hidden ? openFind() : closeFind()));

  function openFind() {
    if (bar.hidden && input.value) viewer.find(input.value);
    bar.hidden = false;
    press(findButton, true);
    input.focus();
    input.select();
  }

  function closeFind() {
    bar.hidden = true;
    press(findButton, false);
    viewer.find("");
    viewer.focus();
  }

  input.oninput = () => viewer.find(input.value);
  viewer.onFind((found) => (count.textContent = findText({ query: input.value, ...found })));
  addEventListener("keydown", (event) => {
    if (isFindKey(event, isMac)) {
      event.preventDefault();
      openFind();
    } else if (event.key === "Escape" && !bar.hidden) {
      event.preventDefault();
      closeFind();
    } else if (event.key === "Enter" && event.target === input && !event.isComposing) {
      event.preventDefault();
      next(event.shiftKey);
    }
  });

  const panel = document.createElement("nav");
  panel.id = "outline";
  panel.hidden = true;
  panel.setAttribute("aria-label", "Outline");
  const outlineButton = tool("outline", "Outline", () => {
    panel.hidden = !panel.hidden;
    press(outlineButton, !panel.hidden);
    refresh();
  });

  const list = (items) => {
    const made = document.createElement("ul");
    for (const { title, dest, items: inner } of items) {
      const item = document.createElement("li");
      const link = button(title, "", () => viewer.goToDest(dest));
      link.textContent = title;
      item.append(link);
      if (inner.length) item.append(list(inner));
      made.append(item);
    }
    return made;
  };

  let asked = 0;
  /** Reads the outline of the PDF now on screen. */
  async function refresh() {
    if (panel.hidden) return;
    const mine = ++asked;
    const items = await viewer.outline();
    if (mine !== asked) return;
    const none = document.createElement("p");
    none.textContent = viewer.pageCount ? NO_OUTLINE : "";
    const { scrollTop } = panel;
    panel.replaceChildren(items.length ? list(items) : none);
    panel.scrollTop = scrollTop;
  }

  let dark = false;
  function setDark(on) {
    dark = on;
    pages.classList.toggle("dark", on);
    press(darkButton, on);
  }
  const darkButton = tool("dark", "Dark pages", () => {
    setDark(!dark);
    onDark(dark);
  });

  let following = false;
  function setFollow(on) {
    following = on;
    press(followButton, on);
  }
  const followButton = tool("follow", "Follow the cursor", () => {
    setFollow(!following);
    onFollow(following);
  });

  header.querySelector('[data-control="fit"]').after(findButton, outlineButton, darkButton);
  if (onFollow) darkButton.after(followButton);
  header.after(bar);
  pages.before(panel);
  return { setDark, setFollow, refresh };
}
