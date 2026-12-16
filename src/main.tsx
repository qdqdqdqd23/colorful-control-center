import React from "react";
import ReactDOM from "react-dom/client";
import "./fonts";
import App from "./App";
import { TooltipProvider } from "./components/Tooltip";
import "./styles/tokens.css";
import "./styles/base.css";

ReactDOM.createRoot(document.getElementById("root") as HTMLElement).render(
  <React.StrictMode>
    <TooltipProvider><App /></TooltipProvider>
  </React.StrictMode>,
);
