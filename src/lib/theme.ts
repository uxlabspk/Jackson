let mode: "system" | "light" | "dark" = "system";
const mq = window.matchMedia("(prefers-color-scheme: dark)");

function paint() {
  const dark = mode === "dark" || (mode === "system" && mq.matches);
  document.documentElement.classList.toggle("dark", dark);
}

mq.addEventListener("change", paint);

export function applyTheme(m: "system" | "light" | "dark") {
  mode = m;
  paint();
}
