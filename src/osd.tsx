import { createRoot } from "react-dom/client";
import "./fonts";
import { OsdHost } from "./components/OsdHost";
import "./styles/tokens.css";
import "./styles/surface.css";
import "./styles/osd.css";

createRoot(document.getElementById("root") as HTMLElement).render(<OsdHost />);
