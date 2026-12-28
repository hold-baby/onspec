import { closeMainWindow, getApplications, open, showToast, Toast } from "@raycast/api";
import { execFile } from "node:child_process";
import { promisify } from "node:util";

const BUNDLE_ID = "io.github.hold-baby.onspec";
const DOWNLOAD_URL = "https://hold-baby.github.io/onspec/download.html";

const execFileAsync = promisify(execFile);

/** 把 onspec:// 链接交给 Onspec（`open -g`，不抢前台）；没装 Onspec 时弹提示并给下载入口。 */
export async function openOnspec(url: string): Promise<void> {
  const applications = await getApplications();
  if (!applications.some((app) => app.bundleId === BUNDLE_ID)) {
    await showToast({
      style: Toast.Style.Failure,
      title: "Onspec is not installed",
      message: "Download it from GitHub.",
      primaryAction: {
        title: "Open Download Page",
        onAction: () => open(DOWNLOAD_URL),
      },
    });
    return;
  }

  // 先关 Raycast 窗口，免得它出现在截图里
  await closeMainWindow();
  try {
    await execFileAsync("open", ["-g", url]);
  } catch (error) {
    await showToast({
      style: Toast.Style.Failure,
      title: "Could not reach Onspec",
      message: error instanceof Error ? error.message : String(error),
    });
  }
}
