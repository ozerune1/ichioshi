import { mount } from "svelte";
import App from "./App.svelte";
import "./app.css";
import "./themes.css";
import { dpad } from "./lib/dpad";
import { wearLast } from "./lib/theme";
import { tvLayout } from "./lib/tv";

wearLast();
dpad();
tvLayout();

mount(App, { target: document.getElementById("app")! });
