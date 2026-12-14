import { mount } from "svelte";
import App from "./App.svelte";
import "./app.css";
import { dpad } from "./lib/dpad";

dpad();

mount(App, { target: document.getElementById("app")! });
