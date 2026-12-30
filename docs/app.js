const $ = (selector) => document.querySelector(selector);
const menu = $(".menu");
function toggleMenu(open) {
  menu.setAttribute("aria-expanded", String(open));
  $("nav").classList.toggle("open", open);
}
menu.onclick = () => toggleMenu(!$("nav").classList.contains("open"));
$("nav").onclick = () => toggleMenu(false);
document.addEventListener("keydown", (event) => {
  if (event.key === "Escape" && $("nav").classList.contains("open")) {
    toggleMenu(false);
    menu.focus();
  }
});

// Static woven line art. Redraw only when the canvas changes size.
const canvas = $("canvas");
function weave() {
  const width = canvas.clientWidth,
    height = canvas.clientHeight;
  const scale = Math.min(devicePixelRatio, 2);
  canvas.width = width * scale;
  canvas.height = height * scale;
  const ctx = canvas.getContext("2d");
  ctx.scale(scale, scale);
  let seed = 103;
  function random() {
    seed = (seed * 16807) % 2147483647;
    return seed / 2147483647;
  }
  for (let i = 0; i < width * 0.54; i++) {
    const x = random() * width,
      y = random() * height;
    ctx.fillStyle = "rgba(199,182,255," + (0.08 + random() ** 4 * 0.7) + ")";
    ctx.beginPath();
    ctx.arc(x, y, 0.3 + random() ** 3 * 1.1, 0, Math.PI * 2);
    ctx.fill();
  }
  const top = $("#demo").offsetTop;
  const small = width < 800;
  ctx.translate(0, top);
  ctx.scale(width / 1440, small ? 0.53 : 1);
  ctx.globalCompositeOperation = "lighter";
  for (const side of [0, 1]) {
    ctx.save();
    if (side) {
      ctx.translate(1440, 0);
      ctx.scale(-1, 1);
    }
    const glow = ctx.createRadialGradient(162, 0, 0, 162, 0, 435);
    glow.addColorStop(0, "#4c21bd40");
    glow.addColorStop(1, "#3e109000");
    ctx.fillStyle = glow;
    ctx.fillRect(-10, -435, 610, 870);
    for (let layer = 0; layer < 2; layer++) {
      for (let i = 0; i <= 72; i++) {
        const t = i / 72;
        const y = (side ? -15 : -195) + (side ? -205 : 265) * t;
        ctx.beginPath();
        if (!layer) {
          ctx.moveTo(-5, y);
          ctx.bezierCurveTo(
            170,
            y + (side ? 205 : -125) + t * 96,
            200 + 70 * t,
            (side ? -328 : 310) + (side ? 374 : -277) * t,
            415,
            56 + t * 86,
          );
          ctx.bezierCurveTo(542, 106 + t * 86, 620, 145, 770, 176);
        } else {
          ctx.moveTo(-5, 196 - 160 * t);
          ctx.bezierCurveTo(
            157,
            146 - t * 228,
            200,
            -169 + t * 160,
            365,
            33 + t * 32,
          );
          ctx.bezierCurveTo(470, 141 + t * 32, 590, 134, 790, 164);
        }
        ctx.lineWidth = small ? 1.6 : 0.85;
        ctx.strokeStyle = layer
          ? "rgba(92,88,255," + (0.09 + 0.31 * t ** 4) + ")"
          : "rgba(151,79,255," + (0.17 + 0.46 * (1 - t) ** 5) + ")";
        ctx.stroke();
      }
    }
    ctx.restore();
  }
}
new ResizeObserver(weave).observe(canvas);
document.fonts.ready.then(weave);

// A scripted example only. No user input is evaluated or sent anywhere.
const examples = [
  [
    "git add .",
    "git di",
    [
      ["git diff --cached", "Review staged changes"],
      ["git diff", "Recent history"],
      ["git diff --stat", "Recent history"],
    ],
  ],
  [
    "cd ~/projects/atlas",
    "pn",
    [
      ["pnpm dev", "Discovered in this project"],
      ["pnpm build", "Discovered in this project"],
      ["pnpm lint", "Discovered in this project"],
    ],
  ],
];
let example = 0,
  timer;
const demo = $("#demo"),
  play = $("#play"),
  list = $("#list"),
  options = $("#options");
function stop() {
  clearTimeout(timer);
  play.setAttribute("aria-pressed", "false");
  play.lastChild.textContent = "Play demo";
}
function choices(open) {
  list.setAttribute("aria-expanded", String(open));
  list.querySelector("span").textContent = open ? "Hide list" : "Show top 3";
  options.hidden = !open;
}
function accept(command) {
  $("#typed").textContent = command;
  $("#ghost").textContent = "";
  $("#accept").disabled = true;
  $("#feedback").textContent = "Accepted · Ready to edit";
  choices(false);
}
function show(index, length = examples[index][1].length) {
  example = index;
  const [prior, prefix, commands] = examples[index];
  $("#prior").textContent = prior;
  $("#typed").textContent = prefix.slice(0, length);
  $("#ghost").textContent =
    length === prefix.length ? commands[0][0].slice(length) : "";
  $("#accept").disabled = length !== prefix.length;
  $("#feedback").textContent = "";
  choices(false);
  options.replaceChildren();
  for (const [command, reason] of commands) {
    const button = document.createElement("button");
    const name = document.createElement("span");
    name.textContent = command;
    button.append(name, reason);
    button.onclick = () => {
      stop();
      accept(command);
      demo.focus({ preventScroll: true });
    };
    options.append(button);
  }
}
$("#reset").onclick = () => {
  stop();
  show(0);
};
$("#accept").onclick = () => {
  stop();
  accept(examples[example][2][0][0]);
};
list.onclick = () => {
  const open = options.hidden;
  stop();
  show(example);
  choices(open);
};
demo.onkeydown = (event) => {
  if (event.key === "ArrowRight" || (event.ctrlKey && event.key === "g")) {
    event.preventDefault();
    $(event.ctrlKey ? "#list" : "#accept").click();
  }
  if (event.key === "Escape") {
    stop();
    show(example);
    demo.focus();
  }
};
play.onclick = () => {
  if (play.getAttribute("aria-pressed") === "true") {
    stop();
    show(example);
    return;
  }
  if (demo.getBoundingClientRect().bottom > innerHeight)
    demo.scrollIntoView({ block: "center" });
  demo.focus({ preventScroll: true });
  if (matchMedia("(prefers-reduced-motion: reduce)").matches) {
    show(1 - example);
    choices(true);
    return;
  }
  play.setAttribute("aria-pressed", "true");
  play.lastChild.textContent = "Stop demo";
  function type(index, n) {
    show(index, n);
    if (n < examples[index][1].length) {
      timer = setTimeout(() => type(index, n + 1), 145);
    } else {
      timer = setTimeout(() => {
        accept(examples[index][2][0][0]);
        if (!index) timer = setTimeout(() => type(1, 0), 1300);
        else
          timer = setTimeout(() => {
            stop();
            show(1);
            choices(true);
          }, 1200);
      }, 1300);
    }
  }
  type(0, 0);
};
show(0);

let notice;
for (const button of document.querySelectorAll(".snippet button")) {
  button.onclick = async () => {
    const code = button.previousElementSibling;
    try {
      await navigator.clipboard.writeText(code.textContent);
      $("#copied").textContent = "Command copied";
    } catch {
      window.getSelection().selectAllChildren(code);
      $("#copied").textContent =
        "Command selected. Press Ctrl+C or ⌘C to copy.";
    }
    clearTimeout(notice);
    notice = setTimeout(() => ($("#copied").textContent = ""), 3000);
  };
}
