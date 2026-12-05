import "./styles.css";
import { startEditor } from "./editor";
import { startOverlay } from "./overlay";

const root = document.getElementById("app")!;
if (window.location.hash === "#editor") {
  startEditor(root);
} else {
  startOverlay(root);
}
