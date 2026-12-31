import { mount } from "svelte";
import App from "./App.svelte";
import "./styles/tokens.css";

const target = document.getElementById("app");
if (!target) {
  throw new Error("Missing #app mount element");
}

// Design preview: `vite dev` with `?fixtures` answers daemon calls and fills the stores with
// sample data (src/dev), so every screen can be designed in a normal browser.
if (import.meta.env.DEV && new URLSearchParams(location.search).has("fixtures")) {
  void import("./dev/fixtures").then(({ installMock, loadFixtures }) => {
    installMock();
    loadFixtures();
    mount(App, { target });
  });
} else {
  mount(App, { target });
}
