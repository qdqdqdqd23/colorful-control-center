import { bundledFontStylesheet } from "./api/window";

const fonts = document.createElement("link");
fonts.rel = "stylesheet";
fonts.href = bundledFontStylesheet();
document.head.append(fonts);
