import { getSelectedFinderItems, showToast, Toast } from "@raycast/api";
import { extname } from "node:path";
import { openOnspec } from "./onspec";

const IMAGE_EXTENSIONS = new Set([".png", ".jpg", ".jpeg"]);

export default async function Command() {
  let paths: string[];
  try {
    paths = (await getSelectedFinderItems()).map((item) => item.path);
  } catch (error) {
    // Finder 不在最前面时会 reject
    await showToast({
      style: Toast.Style.Failure,
      title: "Cannot read the Finder selection",
      message: error instanceof Error ? error.message : String(error),
    });
    return;
  }

  const image = paths.find((path) => IMAGE_EXTENSIONS.has(extname(path).toLowerCase()));
  if (!image) {
    await showToast({
      style: Toast.Style.Failure,
      title: "No image selected",
      message: "Select a PNG or JPEG file in Finder first.",
    });
    return;
  }

  await openOnspec(`onspec://overlay?path=${encodeURIComponent(image)}`);
}
