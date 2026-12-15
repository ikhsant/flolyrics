import "./styles.css";
import { startEditor } from "./editor";
import { startOverlay } from "./overlay";

const root = document.getElementById("app")!;
if (window.location.hash === "#editor" || window.location.hash === "#editor-search") {
  startEditor(root, window.location.hash === "#editor-search");
} else {
  startOverlay(root);
}
