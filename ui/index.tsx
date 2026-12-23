// 联网搜索的界面：设置页，选一个搜索渠道，填 Key 和代理。工具本身由后端经 harness 交给智能体。

import type { Context } from "cordis"
import { GlobeIcon } from "lucide-react"

import { SETTINGS_DIALOG_IDS, settingsPagesList, type SettingsPageEntry } from "@vantaloom/plugin-sdk/plugins/settings/extension-points"
import { registerMessages, t } from "@vantaloom/plugin-sdk/shared/i18n"

import { MESSAGES, NS } from "./i18n"
import { WebSearchSettingsPage } from "./settings-page"

export const inject = ["ui", "backend"]

export function apply(ctx: Context) {
  ctx.effect(() => registerMessages(NS, MESSAGES, "builtin.web-search"))
  ctx.ui.contribute<SettingsPageEntry>(settingsPagesList(SETTINGS_DIALOG_IDS.extensions), {
    id: "web-search",
    group: "extensions",
    order: 30,
    label: () => t(NS, "plugin.name"),
    icon: GlobeIcon,
    description: () => t(NS, "page.description"),
    mode: "scroll",
    render: () => <WebSearchSettingsPage />,
  })
}
