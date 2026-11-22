import { render } from "solid-js/web";
import App from "./App";
import { backend } from "./ipc";
import { initStore } from "./store";
import "./styles.css";

document.addEventListener("contextmenu", (e) => {
  if (!(e.target instanceof HTMLInputElement)) e.preventDefault();
});

initStore().finally(() => {
  render(() => <App />, document.getElementById("root")!);
  requestAnimationFrame(() => backend.ready());
});
