import { mount } from "svelte";
import App from "./App.svelte";
import "./app.css";
import { dpad } from "./lib/dpad";
import { tvLayout } from "./lib/tv";

dpad();
tvLayout();

mount(App, { target: document.getElementById("app")! });
