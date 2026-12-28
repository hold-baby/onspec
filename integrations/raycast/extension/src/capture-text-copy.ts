// 由 integrations/raycast/generate.py 按 commands.json 生成，改那边再重跑。
import { openOnspec } from "./onspec";

export default async function Command() {
  await openOnspec("onspec://capture-text-copy");
}
