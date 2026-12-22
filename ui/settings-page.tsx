// 联网搜索的设置（builtin.web-search，H11）：选一个渠道（Tavily 标准形式 / 博查 / Brave / Serper / 搜索引擎），填它的地址与 Key，
// 每次条数、网络代理、GitHub Token。Key 存 Vault，这里只显示有没有填。渠道失败就报错，不会换渠道。

import * as React from "react"
import { create } from "@bufbuild/protobuf"
import { CommandMetaSchema, QosTier, WebSearchService, type WebSearchSettings } from "@vantaloom/contracts"
import { useWorkbench } from "@vantaloom/workbench-kernel"

import { Button } from "@vantaloom/ui/components/button"
import { Input } from "@vantaloom/ui/components/input"
import { OptionSelect } from "@vantaloom/ui/components/option-select"
import { toast } from "@vantaloom/ui/components/sonner"
import { NetworkProxySelect, useNetworkProxySnapshot } from "@vantaloom/plugin-sdk/plugins/network-proxy/api"
import { useT } from "@vantaloom/plugin-sdk/shared/i18n"

import { NS } from "./i18n"

type Channel = "" | "tavily" | "bocha" | "brave" | "serper" | "engine" | "vmh"

/** 有地址可改的渠道与它们的官方地址（留空 = 官方地址）。 */
const DEFAULT_ENDPOINTS: Partial<Record<Channel, string>> = {
  tavily: "https://api.tavily.com/search",
  bocha: "https://api.bochaai.com/v1/web-search",
  brave: "https://api.search.brave.com/res/v1/web/search",
  serper: "https://google.serper.dev/search",
}

function meta() {
  return create(CommandMetaSchema, { commandId: `web-search-${Date.now()}`, qos: QosTier.P1_CONTROL, targetNodeId: "local" })
}

function Row({ label, children }: { label: string; children: React.ReactNode }) {
  return (
    <div className="flex min-h-12 items-center justify-between gap-4 border-b border-border px-4 py-2 last:border-b-0">
      <span className="shrink-0 text-body text-foreground">{label}</span>
      <div className="flex min-w-0 flex-1 items-center justify-end gap-2">{children}</div>
    </div>
  )
}

export function WebSearchSettingsPage() {
  const _t = useT(NS)
  const ctx = useWorkbench()
  const rpc = React.useMemo(() => ctx.backend.transport.client(WebSearchService), [ctx])
  const proxySnap = useNetworkProxySnapshot()
  const [saved, setSaved] = React.useState<WebSearchSettings | null>(null)
  const [error, setError] = React.useState<string | null>(null)
  const [channel, setChannel] = React.useState<Channel>("")
  const [endpoints, setEndpoints] = React.useState<Record<string, string>>({})
  const [engine, setEngine] = React.useState("bing")
  const [maxResults, setMaxResults] = React.useState("")
  const [proxyId, setProxyId] = React.useState("")
  const [keyDraft, setKeyDraft] = React.useState("")
  const [githubDraft, setGithubDraft] = React.useState("")
  const [busy, setBusy] = React.useState(false)

  const adopt = React.useCallback((s: WebSearchSettings) => {
    setSaved(s)
    setChannel((s.channel || "") as Channel)
    setEndpoints({ ...s.endpoints })
    setEngine(s.engine || "bing")
    setMaxResults(s.maxResults ? String(s.maxResults) : "")
    // 没设过 = 跟随默认代理（代理下拉把空值显示成跟随默认；存下的要和显示的一样，空串在后端是直连）。
    setProxyId(s.proxyId || "default")
    setKeyDraft("")
    setGithubDraft("")
  }, [])

  React.useEffect(() => {
    let live = true
    rpc
      .getWebSearchSettings({ meta: meta() })
      .then((res) => live && res.settings && adopt(res.settings))
      .catch((err: unknown) => live && setError(err instanceof Error ? err.message : String(err)))
    return () => {
      live = false
    }
  }, [rpc, adopt])

  const keySet = Boolean(saved?.channelsWithKey.includes(channel))
  const save = (extra: { clearKey?: boolean; clearGithub?: boolean } = {}) => {
    const n = maxResults.trim() === "" ? 0 : Number(maxResults)
    if (!Number.isInteger(n) || n < 0 || n > 20) {
      toast.error(_t("error.maxResults"))
      return
    }
    setBusy(true)
    rpc
      .saveWebSearchSettings({
        meta: meta(),
        settings: { channel, endpoints, engine, maxResults: n, proxyId },
        setKeys: keyDraft.trim() && channel && channel !== "engine" && channel !== "vmh" ? { [channel]: keyDraft.trim() } : {},
        clearKeys: extra.clearKey && channel ? [channel] : [],
        setGithubToken: githubDraft.trim(),
        clearGithubToken: Boolean(extra.clearGithub),
      })
      .then((res) => {
        if (res.settings) adopt(res.settings)
        toast.success(_t("toast.saved"))
      })
      .catch((err: unknown) => void toast.error(err instanceof Error ? err.message : String(err)))
      .finally(() => setBusy(false))
  }

  if (error) return <p className="px-1 text-label text-destructive">{_t("error.load", { error })}</p>
  if (!saved) return <p className="px-1 text-label text-muted-foreground">{_t("state.loading")}</p>

  const vmhAvailable = saved.channelsWithKey.includes("vmh")
  const visibleChannels: Channel[] = [
    "",
    ...(vmhAvailable || channel === "vmh" ? (["vmh"] as Channel[]) : []),
    "tavily",
    "bocha",
    "brave",
    "serper",
    "engine",
  ]
  const channelOptions = visibleChannels.map((c) => ({
    value: c || "none",
    label: _t(`channel.${c || "none"}`),
  }))
  const endpointDefault = DEFAULT_ENDPOINTS[channel]

  return (
    <section className="overflow-hidden rounded-xl border border-border">
      <div className="flex h-11 items-center justify-between gap-3 border-b border-border px-4">
        <h3 className="text-body font-semibold text-foreground">{_t("section.channel")}</h3>
        <Button type="button" size="sm" onClick={() => save()} disabled={busy}>
          {_t("action.save")}
        </Button>
      </div>
      <Row label={_t("field.channel")}>
        <OptionSelect
          size="sm"
          className="w-56"
          aria-label={_t("field.channel")}
          value={channel || "none"}
          onValueChange={(v) => {
            setChannel((v === "none" ? "" : v) as Channel)
            setKeyDraft("")
          }}
          options={channelOptions}
        />
      </Row>
      {endpointDefault ? (
        <Row label={_t("field.endpoint")}>
          <Input
            value={endpoints[channel] ?? ""}
            onChange={(e) => setEndpoints((cur) => ({ ...cur, [channel]: e.target.value }))}
            placeholder={endpointDefault}
            aria-label={_t("field.endpoint")}
            className="h-8 w-96 font-mono text-label"
          />
        </Row>
      ) : null}
      {channel === "vmh" ? (
        <Row label={_t("field.vmhStatus")}>
          <span className={vmhAvailable ? "text-label text-muted-foreground" : "text-label text-destructive"}>
            {vmhAvailable ? _t("field.vmhReady") : _t("field.vmhOffline")}
          </span>
        </Row>
      ) : null}
      {channel && channel !== "engine" && channel !== "vmh" ? (
        <Row label={_t("field.key")}>
          <Input
            type="password"
            value={keyDraft}
            onChange={(e) => setKeyDraft(e.target.value)}
            placeholder={keySet ? _t("field.keySet") : _t("field.keyEmpty")}
            aria-label={_t("field.key")}
            className="h-8 w-72 font-mono text-label"
          />
          {keySet ? (
            <Button type="button" size="sm" variant="ghost" disabled={busy} onClick={() => save({ clearKey: true })}>
              {_t("action.clear")}
            </Button>
          ) : null}
        </Row>
      ) : null}
      {channel === "engine" ? (
        <Row label={_t("field.engine")}>
          <OptionSelect
            size="sm"
            className="w-56"
            aria-label={_t("field.engine")}
            value={engine}
            onValueChange={setEngine}
            options={[
              { value: "bing", label: "Bing" },
              { value: "duckduckgo", label: "DuckDuckGo" },
            ]}
          />
        </Row>
      ) : null}
      <Row label={_t("field.maxResults")}>
        <Input
          inputMode="numeric"
          value={maxResults}
          onChange={(e) => setMaxResults(e.target.value)}
          placeholder="8"
          aria-label={_t("field.maxResults")}
          className="h-8 w-24 text-label"
        />
      </Row>
      {proxySnap.enabled ? (
        <Row label={_t("field.proxy")}>
          <NetworkProxySelect value={proxyId} onChange={setProxyId} ariaLabel={_t("field.proxy")} className="w-64" />
        </Row>
      ) : null}
      <Row label={_t("field.githubToken")}>
        <Input
          type="password"
          value={githubDraft}
          onChange={(e) => setGithubDraft(e.target.value)}
          placeholder={saved.githubTokenSet ? _t("field.keySet") : _t("field.optional")}
          aria-label={_t("field.githubToken")}
          className="h-8 w-72 font-mono text-label"
        />
        {saved.githubTokenSet ? (
          <Button type="button" size="sm" variant="ghost" disabled={busy} onClick={() => save({ clearGithub: true })}>
            {_t("action.clear")}
          </Button>
        ) : null}
      </Row>
    </section>
  )
}
