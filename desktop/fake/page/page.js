// The page of `--fake`: it does what the real one does first, and shows that it worked.
window.arrivals = [];
new EventSource("/v1/events").addEventListener("change", () => {
  window.arrivals.push(performance.now());
});
const { version } = await (await fetch("/v1/snapshot")).json();
document.getElementById("root").textContent = `The budget at version ${version}`;
