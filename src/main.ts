import { mount } from "svelte";
import "./app.css";
import App from "./App.svelte";
import Notify from "./Notify.svelte";

// The same page serves MultiZilla's own notification window (index.html#notify=…).
const target = document.getElementById("app")!;
export default location.hash.startsWith("#notify=") ? mount(Notify, { target }) : mount(App, { target });
