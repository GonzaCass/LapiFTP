import { createRoot } from "react-dom/client";
import { App } from "./App";
import "./app.css";

// Al desarrollar en el navegador no hay motor: se usan datos inventados.
if (import.meta.env.DEV && !window.ipc) await import("./demo");
createRoot(document.getElementById("root")!).render(<App />);
