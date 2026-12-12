import { useEffect, useState } from "react";
import { open as openFileDialog } from "@tauri-apps/plugin-dialog";
import {
  Check,
  ChevronDown,
  Copy,
  Download,
  FileUp,
  Layers,
  Link2,
  Loader2,
  Search,
  X,
} from "lucide-react";
import * as api from "@/lib/api";
import type { PackwizShare } from "@/lib/types";
import { toast } from "@/lib/toast";
import { useT } from "@/lib/i18n";
import { ActionButton, Collapse, Field, Toggle, inputCls, useClosable } from "@/components/ui";

const EMPTY: PackwizShare = {
  pack_url: "",
  name: null,
  description: null,
  unsup: false,
  shared_by: null,
  icon: null,
  banner: null,
  signing_key: null,
  news_url: null,
  playercount_url: null,
  min_memory_mb: null,
  max_memory_mb: null,
  jvm_args: null,
};

export function PackwizGenerator({
  onClose,
  onError,
}: {
  onClose: () => void;
  onError: (e: string) => void;
}) {
  const t = useT();
  const { closing, close } = useClosable(onClose);
  const [share, setShare] = useState<PackwizShare>(EMPTY);
  const [info, setInfo] = useState<api.PackwizPackInfo | null>(null);
  const [checking, setChecking] = useState(false);
  const [advanced, setAdvanced] = useState(false);
  const [link, setLink] = useState<string | null>(null);
  const [copied, setCopied] = useState(false);
  const [importText, setImportText] = useState("");

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => e.key === "Escape" && close();
    document.addEventListener("keydown", onKey);
    return () => document.removeEventListener("keydown", onKey);
  }, [close]);

  useEffect(() => {
    setLink(null);
    setCopied(false);
  }, [share]);

  const set = <K extends keyof PackwizShare>(k: K, v: PackwizShare[K]) =>
    setShare((s) => ({ ...s, [k]: v }));
  const text = (k: keyof PackwizShare) => (v: string) => set(k, (v === "" ? null : v) as never);
  const num = (k: "min_memory_mb" | "max_memory_mb") => (v: string) => {
    const n = parseInt(v, 10);
    set(k, Number.isFinite(n) && n > 0 ? n : null);
  };

  const check = async () => {
    if (!share.pack_url.trim()) return;
    setChecking(true);
    try {
      const i = await api.packwizPackInfo(share.pack_url);
      setInfo(i);
      setShare((s) => ({
        ...s,
        name: s.name ?? (i.name || null),
        shared_by: s.shared_by ?? (i.author || null),
        icon: s.icon ?? i.icon ?? null,
      }));
    } catch (e) {
      setInfo(null);
      onError(String(e));
    } finally {
      setChecking(false);
    }
  };

  const load = async (input: string) => {
    try {
      const s = await api.resolvePackwizShare(input);
      setShare({ ...EMPTY, ...s });
      setInfo(null);
      setAdvanced(!!(s.signing_key || s.jvm_args || s.min_memory_mb || s.max_memory_mb || s.unsup));
      setImportText("");
    } catch (e) {
      onError(String(e));
    }
  };

  const pickFile = async () => {
    const picked = await openFileDialog({
      multiple: false,
      filters: [{ name: ".packwiz", extensions: ["packwiz", "json"] }],
    });
    if (typeof picked === "string") await load(picked);
  };

  const makeLink = async () => {
    try {
      const l = await api.packwizShareLink(share);
      setLink(l);
      await api.copyText(l);
      setCopied(true);
      toast(t("packwizGen.linkCopied"), "success");
    } catch (e) {
      onError(String(e));
    }
  };

  const save = async () => {
    try {
      const path = await api.savePackwizShare(share);
      toast(t("packwizGen.saved"), "success");
      void api.revealPath(path).catch(() => {});
    } catch (e) {
      onError(String(e));
    }
  };

  const ready = share.pack_url.trim().length > 0;

  return (
    <div
      className={`modal-overlay fixed inset-0 z-[55] grid place-items-center bg-black/60 p-6 backdrop-blur-sm ${
        closing ? "modal-overlay-out" : ""
      }`}
      onMouseDown={(e) => e.target === e.currentTarget && close()}
    >
      <div className="rise relative flex max-h-full w-[560px] max-w-full flex-col overflow-hidden rounded-xl border border-brass-700/30 bg-ink-900 shadow-2xl">
        <div className="flex items-center gap-2 border-b border-edge px-5 py-4">
          <Link2 size={16} className="text-brass-400" />
          <h2 className="text-sm font-semibold text-gray-100">{t("packwizGen.title")}</h2>
          <button
            onClick={close}
            title={t("common.close")}
            className="ml-auto grid h-7 w-7 place-items-center rounded-md text-ink-600 transition hover:bg-ink-800 hover:text-gray-200"
          >
            <X size={16} />
          </button>
        </div>

        <div className="flex flex-col gap-4 overflow-y-auto px-5 py-4">
          <p className="text-xs leading-relaxed text-ink-600">{t("packwizGen.desc")}</p>

          <div className="flex gap-2">
            <input
              className={inputCls}
              placeholder={t("packwizGen.importPlaceholder")}
              value={importText}
              onChange={(e) => setImportText(e.target.value)}
              onKeyDown={(e) => e.key === "Enter" && importText.trim() && load(importText.trim())}
            />
            <button
              onClick={pickFile}
              title={t("packwizGen.openFile")}
              className="flex shrink-0 items-center gap-1.5 rounded-md border border-edge px-3 text-xs text-ink-600 transition hover:border-brass-600/40 hover:text-brass-300"
            >
              <FileUp size={13} /> {t("packwizGen.openFile")}
            </button>
          </div>

          <Field label={t("packwizGen.packUrl")} hint={t("packwizGen.packUrlHint")}>
            <div className="flex gap-2">
              <input
                className={inputCls}
                placeholder="https://raw.githubusercontent.com/you/pack/main/pack.toml"
                value={share.pack_url}
                onChange={(e) => {
                  set("pack_url", e.target.value);
                  setInfo(null);
                }}
                onBlur={() => ready && !info && check()}
              />
              <button
                onClick={check}
                disabled={!ready || checking}
                className="flex shrink-0 items-center gap-1.5 rounded-md border border-edge px-3 text-xs text-ink-600 transition hover:border-brass-600/40 hover:text-brass-300 disabled:opacity-40"
              >
                {checking ? <Loader2 size={13} className="animate-spin" /> : <Search size={13} />}
                {t("packwizGen.check")}
              </button>
            </div>
          </Field>

          {info && (
            <div className="flex items-center gap-3 rounded-lg border border-brass-500/25 bg-ink-950/40 p-3">
              {info.icon ? (
                <img src={info.icon} alt="" className="h-10 w-10 rounded-md object-cover" />
              ) : (
                <div className="grid h-10 w-10 place-items-center rounded-md bg-ink-800 text-brass-400">
                  <Layers size={18} />
                </div>
              )}
              <div className="min-w-0 text-xs">
                <div className="truncate font-medium text-gray-100">
                  {info.name} {info.version && <span className="text-ink-600">v{info.version}</span>}
                </div>
                <div className="text-ink-600">
                  {[info.minecraft && `Minecraft ${info.minecraft}`, info.author].filter(Boolean).join(" · ")}
                </div>
                {info.base && (
                  <div className="mt-0.5 text-brass-300">
                    {t("packwizGen.builtOn", {
                      name: info.base.name || info.base.project,
                      source: info.base.source === "curseforge" ? "CurseForge" : "Modrinth",
                    })}
                  </div>
                )}
              </div>
            </div>
          )}

          <div className="grid grid-cols-2 gap-3">
            <Field label={t("packwizGen.name")}>
              <input className={inputCls} value={share.name ?? ""} onChange={(e) => text("name")(e.target.value)} />
            </Field>
            <Field label={t("packwizGen.sharedBy")}>
              <input
                className={inputCls}
                value={share.shared_by ?? ""}
                onChange={(e) => text("shared_by")(e.target.value)}
              />
            </Field>
          </div>
          <Field label={t("packwizGen.description")}>
            <textarea
              className={`${inputCls} min-h-[64px] resize-y`}
              value={share.description ?? ""}
              onChange={(e) => text("description")(e.target.value)}
            />
          </Field>
          <div className="grid grid-cols-2 gap-3">
            <Field label={t("packwizGen.icon")}>
              <input className={inputCls} placeholder="https://" value={share.icon ?? ""} onChange={(e) => text("icon")(e.target.value)} />
            </Field>
            <Field label={t("packwizGen.banner")}>
              <input className={inputCls} placeholder="https://" value={share.banner ?? ""} onChange={(e) => text("banner")(e.target.value)} />
            </Field>
          </div>

          <button
            onClick={() => setAdvanced((a) => !a)}
            className="flex w-fit items-center gap-1 text-xs text-ink-600 transition hover:text-brass-300"
          >
            <ChevronDown size={13} className={`transition ${advanced ? "rotate-180" : ""}`} />
            {t("packwizGen.advanced")}
          </button>
          <Collapse open={advanced}>
            <div className="flex flex-col gap-3 pb-1">
              <div className="grid grid-cols-2 gap-3">
                <Field label={t("packwizGen.newsUrl")}>
                  <input className={inputCls} value={share.news_url ?? ""} onChange={(e) => text("news_url")(e.target.value)} />
                </Field>
                <Field label={t("packwizGen.playercountUrl")}>
                  <input
                    className={inputCls}
                    value={share.playercount_url ?? ""}
                    onChange={(e) => text("playercount_url")(e.target.value)}
                  />
                </Field>
                <Field label={t("packwizGen.minMemory")}>
                  <input
                    className={inputCls}
                    inputMode="numeric"
                    placeholder="MB"
                    value={share.min_memory_mb ?? ""}
                    onChange={(e) => num("min_memory_mb")(e.target.value)}
                  />
                </Field>
                <Field label={t("packwizGen.maxMemory")}>
                  <input
                    className={inputCls}
                    inputMode="numeric"
                    placeholder="MB"
                    value={share.max_memory_mb ?? ""}
                    onChange={(e) => num("max_memory_mb")(e.target.value)}
                  />
                </Field>
              </div>
              <Field label={t("packwizGen.jvmArgs")}>
                <input
                  className={`${inputCls} font-mono`}
                  placeholder="-XX:+UseG1GC"
                  value={share.jvm_args?.join(" ") ?? ""}
                  onChange={(e) => {
                    const args = e.target.value.split(/\s+/).filter(Boolean);
                    set("jvm_args", args.length ? args : null);
                  }}
                />
              </Field>
              <Toggle
                label={t("packwizGen.unsup")}
                description={t("packwizGen.unsupHint")}
                checked={share.unsup}
                onChange={(v) => set("unsup", v)}
              />
              {share.unsup && (
                <Field label={t("packwizGen.signingKey")}>
                  <input
                    className={`${inputCls} font-mono`}
                    value={share.signing_key ?? ""}
                    onChange={(e) => text("signing_key")(e.target.value)}
                  />
                </Field>
              )}
            </div>
          </Collapse>

          {link && (
            <p className="break-all rounded-lg border border-edge bg-ink-950/40 px-3 py-2 font-mono text-[11px] text-brass-200">
              {link}
            </p>
          )}
        </div>

        <div className="flex gap-2 border-t border-edge px-5 py-4">
          <ActionButton
            icon={copied ? <Check size={15} /> : <Copy size={15} />}
            disabled={!ready}
            onClickAsync={makeLink}
          >
            {t("packwizGen.copyLink")}
          </ActionButton>
          <ActionButton icon={<Download size={15} />} disabled={!ready} onClickAsync={save}>
            {t("packwizGen.saveFile")}
          </ActionButton>
        </div>
      </div>
    </div>
  );
}
