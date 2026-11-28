import { FormEvent, useEffect, useMemo, useRef, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { api, DataAction, DataLocation, errMsg } from "../api";
import { Alert } from "./ui";
import { rich, useT } from "../i18n";
import { HelloMode, HelloTrigger, shouldPromptHello } from "../helloPolicy";
import { FALLBACK_URL } from "../updates";
import { openRelease } from "./UpdateDialog";
import { Boot, BootLine, reducedMotion, StatusLine, useBoot, useScramble } from "./Console";

interface Props {
  isNew: boolean;
  /** Windows Hello está activado: se ofrece como método principal. */
  hello: boolean;
  /** Cuándo lanzar Windows Hello sin que el usuario lo pida (solo con la ventana a la vista y en primer plano). */
  helloMode: HelloMode;
  /** Versión de la app, para la secuencia de arranque. */
  version: string;
  onUnlocked: () => void;
  /** Cambió el fichero de datos (otra carpeta o uno existente): hay que volver a leer el estado. */
  onLocation: () => void;
}

/** Entropía aproximada: longitud × log2(tamaño del alfabeto usado). */
function entropyBits(pw: string): number {
  let pool = 0;
  if (/[a-z]/.test(pw)) pool += 26;
  if (/[A-Z]/.test(pw)) pool += 26;
  if (/\d/.test(pw)) pool += 10;
  if (/[^A-Za-z0-9]/.test(pw)) pool += 33;
  return pool ? Math.round(pw.length * Math.log2(pool)) : 0;
}

type Phase = "idle" | "busy" | "err" | "ok";

/** Campo de contraseña de consola: puntos y cursor de bloque; el `<input>` real va encima, transparente. */
function PwLine({ label, value, onChange, focus, setFocus, disabled, autoFocus, ariaLabel, invalid, msg }: {
  label: string;
  value: string;
  onChange: (v: string) => void;
  focus: boolean;
  setFocus: (v: boolean) => void;
  disabled: boolean;
  autoFocus?: boolean;
  ariaLabel: string;
  invalid?: boolean;
  msg?: React.ReactNode;
}) {
  return (
    <label className="pwl">
      <span className="who">{label}</span>
      <span className="dots">{"•".repeat(Math.min(value.length, 18))}</span>
      {focus && !disabled && <span className="cur" aria-hidden="true" />}
      {msg}
      <input
        className="ghost"
        type="password"
        autoComplete="off"
        autoFocus={autoFocus}
        aria-label={ariaLabel}
        aria-invalid={invalid || undefined}
        value={value}
        disabled={disabled}
        onChange={(e) => onChange(e.target.value)}
        onFocus={() => setFocus(true)}
        onBlur={() => setFocus(false)}
      />
    </label>
  );
}

export function UnlockScreen({ isNew, hello, helloMode, version, onUnlocked, onLocation }: Props) {
  const t = useT();
  const [pw, setPw] = useState("");
  const [pw2, setPw2] = useState("");
  const [focus, setFocus] = useState<0 | 1 | 2>(0);
  const [phase, setPhase] = useState<Phase>("idle");
  const [shake, setShake] = useState<"sa" | "sb" | "">("");
  const [tries, setTries] = useState(0);
  const [echo, setEcho] = useState<string[]>([]);
  // Líneas que se añaden a la secuencia de arranque (procesando, errores, acceso concedido).
  const [ulog, setUlog] = useState<BootLine[]>([]);
  const [mismatchShown, setMismatchShown] = useState(false);
  // Dónde está el fichero de datos. Solo se muestra en el primer uso (o si el fichero elegido no está).
  const [loc, setLoc] = useState<DataLocation | null>(null);
  const [locOpen, setLocOpen] = useState(false);
  const [missing, setMissing] = useState(false);
  // El fichero de datos lo guardó una versión de la app más nueva: se ofrece actualizar en vez de un error.
  const [newer, setNewer] = useState<string | null>(null);

  const idle = helloMode === "interaction";
  const bootLines = useMemo<BootLine[]>(() => {
    const l: BootLine[] = [{ lvl: "ok", txt: t("c.bootStart", { v: version || "…" }) }];
    if (isNew) l.push({ lvl: "info", txt: t("c.bootNoConfig") });
    else l.push({ lvl: "ok", txt: t("c.bootConfig") });
    if (hello && !isNew) l.push({ lvl: "ok", txt: t("c.bootHello") });
    if (idle && !isNew) l.push({ lvl: "warn", txt: t("c.bootIdle", { t: "05:00" }) });
    l.push({ lvl: "info", txt: isNew ? t("c.bootCreate") : t("c.bootWait") });
    return l;
  }, [t, version, isNew, hello, idle]);
  const [booted] = useBoot(bootLines);

  const titleReal = isNew && phase !== "ok"
    ? t("c.titleNew")
    : phase === "ok" ? t("c.titleGranted") : phase === "err" ? t("c.titleDenied") : idle ? t("c.titleIdle") : t("c.titleLocked");
  const [titleA, titleB] = useScramble(titleReal, `${phase}-${tries}`);

  const log = (lvl: BootLine["lvl"], txt: string) => setUlog((u) => [...u, { lvl, txt }].slice(-2));

  const fail = (msg: string) => {
    setPhase("err");
    setTries((n) => n + 1);
    // Alterna la animación para que vuelva a vibrar en fallos seguidos.
    setShake((s) => (s === "sa" ? "sb" : "sa"));
    log("err", msg);
  };

  /** Si el error es «fichero de una versión más nueva», muestra el panel de actualización; si no, el error normal. */
  function failWith(err: unknown) {
    if (err && typeof err === "object" && (err as { code?: string }).code === "dataNewer") {
      setNewer((err as { arg?: string }).arg ?? "");
      setPhase("idle");
      api.dataLocation().then(setLoc).catch(() => {});
      return;
    }
    fail(errMsg(err));
  }

  useEffect(() => {
    if (isNew) api.dataLocation().then((l) => { setLoc(l); setMissing(!l.isDefault); }).catch(() => {});
  }, [isNew]);

  async function changeLocation(action: DataAction) {
    try {
      const r = await api.changeDataLocation(action, false);
      if (r) {
        setLoc(r);
        setMissing(false);
        setLocOpen(false);
        onLocation();
      }
    } catch (err) {
      fail(errMsg(err));
    }
  }

  // Éxito: «Acceso concedido» un instante y a la pantalla principal.
  function granted() {
    setPhase("ok");
    log("ok", t("c.granted"));
    window.setTimeout(onUnlocked, reducedMotion() ? 0 : 450);
  }

  const inFlight = useRef(false);

  async function useHello() {
    if (inFlight.current) return;
    inFlight.current = true;
    setPhase("busy");
    log("info", t("c.busy"));
    try {
      await api.helloUnlock();
      granted();
    } catch (err) {
      if (err && typeof err === "object" && (err as { code?: string }).code === "dataNewer") failWith(err);
      else fail(t("unlock.helloFail", { err: errMsg(err) }));
    } finally {
      inFlight.current = false;
    }
  }

  // Hello solo se lanza solo una vez por pantalla de bloqueo («armado»): si el usuario lo cancela o falla,
  // ya no vuelve a saltar y queda el botón. Y nunca con la ventana fuera de vista (ver helloPolicy).
  const armed = useRef(hello && !isNew);

  useEffect(() => {
    if (!hello || isNew) return;
    const attempt = (trigger: HelloTrigger) => {
      if (!armed.current || inFlight.current || !shouldPromptHello(helloMode, trigger)) return;
      armed.current = false;
      useHello();
    };
    const onReturn = () => attempt("return");
    const onInteraction = () => attempt("interaction");

    attempt("mount");
    window.addEventListener("focus", onReturn);
    document.addEventListener("visibilitychange", onReturn);
    const unlisten = listen("focus-search", onReturn);
    const interactive = helloMode === "interaction" ? (["pointerdown", "pointermove", "keydown"] as const) : [];
    interactive.forEach((e) => window.addEventListener(e, onInteraction));
    return () => {
      window.removeEventListener("focus", onReturn);
      document.removeEventListener("visibilitychange", onReturn);
      interactive.forEach((e) => window.removeEventListener(e, onInteraction));
      unlisten.then((f) => f());
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [hello, isNew, helloMode]);

  function onPw(v: string) {
    // Eco decorativo: 2 dígitos hex aleatorios por carácter. No dice nada de la contraseña.
    setEcho((ec) => {
      const next = ec.slice(0, v.length);
      while (next.length < v.length) next.push(Math.floor(Math.random() * 256).toString(16).padStart(2, "0"));
      return next;
    });
    setPw(v);
    if (phase === "err") setPhase("idle");
  }

  async function submit(e?: FormEvent) {
    e?.preventDefault();
    if (phase === "busy" || phase === "ok") return;
    if (isNew && pw !== pw2) {
      setMismatchShown(true);
      return fail(t("unlock.mismatch"));
    }
    setPhase("busy");
    log("info", t("c.busy"));
    try {
      await api.unlock(pw);
      setPw("");
      setPw2("");
      setEcho([]);
      granted();
    } catch (err) {
      failWith(err);
    }
  }

  const bits = entropyBits(pw);
  const filled = Math.min(16, Math.round(bits / 8));
  const barsCls = bits >= 80 ? "hi" : bits < 50 ? "lo" : "";
  const mismatch = isNew && mismatchShown && pw2 !== "" && pw !== pw2;
  const busy = phase === "busy" || phase === "ok";
  const ready = isNew ? pw !== "" && pw2 !== "" : pw !== "";
  const authCls = `pn auth ${phase === "err" ? `err ${shake}` : phase === "ok" ? "ok" : ""} ${busy ? "dis" : ""}`;

  return (
    <>
      <form className="lk" onSubmit={submit}>
        <Boot lines={[...booted, ...ulog]} />
        <h1 aria-label={titleReal.replace("\n", " ")}>
          {titleA}<span className="sc glow">{titleB}</span><span className="cur" aria-hidden="true" />
        </h1>
        <p className="lede">{rich(t(isNew ? "c.ledeNew" : "c.ledeLocked"))}</p>

        {isNew ? (
          <div className={authCls}>
            <span className="lg">{t("c.newKey")}</span>
            <span className="cmdl"><b>kp@local</b>:~$ init --master</span>
            <PwLine label={t("c.password")} value={pw} onChange={onPw} focus={focus === 1} setFocus={(v) => setFocus(v ? 1 : 0)} disabled={busy} autoFocus ariaLabel={t("unlock.master")} />
            <PwLine
              label={t("c.repeat")}
              value={pw2}
              onChange={(v) => { setPw2(v); setMismatchShown(false); if (phase === "err") setPhase("idle"); }}
              focus={focus === 2}
              setFocus={(v) => setFocus(v ? 2 : 0)}
              disabled={busy}
              ariaLabel={t("unlock.repeat")}
              invalid={mismatch}
              msg={mismatch ? <span className="msg" style={{ color: "var(--kp-err)" }}>{t("c.mismatch")}</span> : undefined}
            />
            <div className="ent" aria-label={t("c.bits", { n: bits })}>
              <span>{t("c.entropy")}</span>
              <span className={`bars ${barsCls}`}>{Array.from({ length: 16 }, (_, i) => <i key={i} className={i < filled ? "on" : ""} />)}</span>
              <span>{t("c.bits", { n: bits })}</span>
            </div>
          </div>
        ) : (
          <div className={authCls}>
            <span className="lg">{t("c.auth")}</span>
            <span className="cmdl"><b>kp@local</b>:~$ unlock --master</span>
            <PwLine label={t("c.password")} value={pw} onChange={onPw} focus={focus === 1} setFocus={(v) => setFocus(v ? 1 : 0)} disabled={busy} autoFocus={!hello} ariaLabel={t("unlock.master")} invalid={phase === "err"} />
            <span className="echo" aria-hidden="true">{echo.length ? `0x ${echo.slice(-24).join(" ")}` : "0x — — — —"}</span>
          </div>
        )}

        <button className={`go ${phase === "busy" ? "busy" : ""}`} disabled={!ready && phase !== "busy"}>
          <span>{phase === "busy" ? t("c.busyBtn") : isNew ? t("c.createBtn") : t("c.unlockBtn")}</span>
          <span>⏎</span>
        </button>
        {hello && !isNew && (
          <button type="button" className="btn btn-block" style={{ marginTop: 8 }} disabled={busy} onClick={useHello}>
            {t("c.helloBtn")}
          </button>
        )}

        {newer !== null && (
          <div style={{ marginTop: 12 }}>
            <Alert kind="info">
              <b>{t("unlock.newerTitle")}</b> {t("unlock.newerBody")} {newer && t("unlock.newerReq", { v: newer })}
              <div className="btns" style={{ marginTop: 8 }}>
                <button type="button" className="btn pri sm" onClick={() => openRelease(FALLBACK_URL)}>{t("unlock.newerGet")}</button>
              </div>
            </Alert>
          </div>
        )}

        {(isNew || newer !== null) && loc && (
          <div className="dataloc">
            {missing && <Alert kind="info">{t("data.missing")}</Alert>}
            <div className="help">
              {t("data.where")} <span className="dataloc-path" title={loc.path}>{loc.path}</span>
            </div>
            {locOpen ? (
              <div className="btns">
                <button type="button" className="btn sm" onClick={() => changeLocation("folder")}>{t("data.chooseFolder")}</button>
                <button type="button" className="btn sm" onClick={() => changeLocation("existing")}>{t("data.useExisting")}</button>
                {!loc.isDefault && <button type="button" className="btn ghost sm" onClick={() => changeLocation("default")}>{t("data.useDefault")}</button>}
              </div>
            ) : (
              <button type="button" className="link-btn" onClick={() => setLocOpen(true)}>{t("data.change")}</button>
            )}
          </div>
        )}
      </form>
      <StatusLine screen={isNew ? "init" : "lock"}>
        {!isNew && <span className="sg">{t("c.tries", { n: tries })}</span>}
        <span className={phase === "ok" ? "sg ok glow" : phase === "err" ? "sg err" : "sg b blink"}>
          <span className="d" />
          {phase === "ok" ? t("c.openSl") : phase === "err" ? t("c.deniedSl") : isNew ? t("c.unconfigured") : t("c.locked")}
        </span>
      </StatusLine>
    </>
  );
}
