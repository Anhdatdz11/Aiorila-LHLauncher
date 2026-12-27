import React from "react";
import ReactDOM from "react-dom/client";
import App from "./App";
import "./index.css";

// Pictures, links and middle-click scrolling behave like a web page by default.
window.addEventListener("dragstart", (e) => e.preventDefault());
window.addEventListener("mousedown", (e) => {
  if (e.button === 1) e.preventDefault();
});

ReactDOM.createRoot(document.getElementById("root")!).render(
  <React.StrictMode>
    <App />
  </React.StrictMode>
);
