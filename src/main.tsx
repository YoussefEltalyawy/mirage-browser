import { render } from "solid-js/web";
import App from "./App";
import { send } from "./ipc";
import { initStore } from "./store";
import "./styles.css";
import "./ui.css";

document.addEventListener("contextmenu", (e) => {
  if (!(e.target instanceof HTMLInputElement)) e.preventDefault();
});

initStore();
render(() => <App />, document.getElementById("root")!);
// The host replies with the full state, then restores the visible tab.
requestAnimationFrame(() => send({ kind: "ready" }));
