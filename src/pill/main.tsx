import React from "react";
import ReactDOM from "react-dom/client";
import "../shared/tokens.css";
import "./pill.css";
import { Pill } from "./Pill";

ReactDOM.createRoot(document.getElementById("root") as HTMLElement).render(
  <React.StrictMode>
    <Pill />
  </React.StrictMode>,
);
