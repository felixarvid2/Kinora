import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { prepareLanguage, setLanguage } from "./i18n";
import { App } from "./App";
import "./styles/index.css";

const root = createRoot(document.getElementById("root")!);
function openApp() {
  root.render(<StrictMode><App /></StrictMode>);
}

if (window.__KINORA_LOCKED__) {
  void import("./components/UnlockProfile").then(async ({ UnlockProfile }) => {
    const language = window.__KINORA_LANG__ ?? "en";
    await prepareLanguage(language);
    setLanguage(language);
    root.render(<StrictMode><UnlockProfile openApp={openApp} /></StrictMode>);
  });
} else openApp();
