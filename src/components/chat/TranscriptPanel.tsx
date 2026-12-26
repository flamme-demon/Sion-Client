import { useEffect, useMemo, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { useAppStore } from "../../stores/useAppStore";
import { useMatrixStore } from "../../stores/useMatrixStore";
import { useTranscriptStore, type Reunion } from "../../stores/useTranscriptStore";
import { getRoomMembers } from "../../services/matrixService";
import { chargerReunion } from "../../services/reunions";
import { MarkdownRenderer } from "./MarkdownRenderer";
import "./TextPanel.css";

/**
 * Meetings read in advance when the list opens, to show which ones have a
 * summary; the others are read when they are opened.
 */
const RELUES_D_AVANCE = 5;
/**
 * Beyond this, a meeting without a known end is an application that was closed
 * abruptly.
 */
const DUREE_MAX_MS = 12 * 3600 * 1000;

/**
 * Stable colour per person, to recognise them from one sentence to the next.
 */
function couleur(identite: string): string {
  let h = 0;
  for (let i = 0; i < identite.length; i++) h = ((h << 5) - h + identite.charCodeAt(i)) | 0;
  return `hsl(${Math.abs(h) % 360}, 65%, 60%)`;
}

function heure(ts: number): string {
  const d = new Date(ts);
  return `${String(d.getHours()).padStart(2, "0")}:${String(d.getMinutes()).padStart(2, "0")}`;
}

const AUCUNE: never[] = [];

function useReunion({ salon, creeLe }: Reunion) {
  const phrases = useTranscriptStore((s) => s.entries[salon]) ?? AUCUNE;
  const session = useTranscriptStore((s) => s.history[salon]?.[0]);
  const resume = useTranscriptStore((s) => session && s.summaries[salon]?.[session.id]);
  const debut = session?.ts ?? creeLe;
  const enCours = !!session && session.endedAt == null && Date.now() - debut < DUREE_MAX_MS;
  return { phrases, resume, debut, fin: session?.endedAt, enCours };
}

function DateReunion({ debut, fin }: { debut: number; fin?: number }) {
  const { i18n } = useTranslation();
  return <>{new Date(debut).toLocaleDateString(i18n.language, { weekday: "short", day: "numeric", month: "short" })} · {heure(debut)}{fin != null && `–${heure(fin)}`}</>;
}

function Ligne({ reunion, ouvrir }: { reunion: Reunion; ouvrir: () => void }) {
  const { t } = useTranslation();
  const { phrases, resume, debut, fin, enCours } = useReunion(reunion);
  return (
    <button type="button" className="sion-transcript-session" onClick={ouvrir}>
      <span>
        <strong><DateReunion debut={debut} fin={fin} /></strong>
        {phrases.length > 0 && <small>{t("transcript.segmentCount", { count: phrases.length })}</small>}
      </span>
      {enCours && <em className="sion-transcript-pastille" data-en-cours>{t("transcript.sessionOngoing")}</em>}
      {resume && <em className="sion-transcript-pastille">{t("transcript.summaryAvailable")}</em>}
    </button>
  );
}

function Lecture({ reunion, retour }: { reunion: Reunion; retour: () => void }) {
  const { t } = useTranslation();
  const { phrases, resume, debut, fin, enCours } = useReunion(reunion);
  const [etat, setEtat] = useState<"charge" | "pret" | "erreur">("charge");
  const [essai, setEssai] = useState(0);
  const [choix, setChoix] = useState<"resume" | "texte" | null>(null);
  const [copie, setCopie] = useState(false);
  const liste = useRef<HTMLDivElement>(null);
  const suivre = useRef(false);
  const versionCache = useMatrixStore((s) => s.pinnedVersion);
  const noms = useMemo(() => {
    void versionCache;
    return new Map(getRoomMembers(reunion.parent).map((m) => [m.userId, m.displayName]));
  }, [reunion.parent, versionCache]);
  const vue = resume ? choix ?? "resume" : "texte";

  useEffect(() => {
    let actif = true;
    setEtat("charge");
    chargerReunion(reunion.salon).then(() => { if (actif) setEtat("pret"); }, (err) => {
      console.warn("[Sion][transcribe] réunion illisible :", err);
      if (actif) setEtat("erreur");
    });
    return () => { actif = false; };
  }, [reunion.salon, essai]);

  // Meeting in progress: follow the new sentences, except while reading back.
  useEffect(() => {
    if (enCours && suivre.current && liste.current) liste.current.scrollTop = liste.current.scrollHeight;
  }, [phrases.length, enCours]);

  const copier = () => navigator.clipboard.writeText(resume!.text).then(() => {
    setCopie(true);
    setTimeout(() => setCopie(false), 1500);
  }).catch(() => {});

  return (
    <div className="sion-transcript">
      <div className="sion-transcript-entete">
        <button type="button" className="sion-transcript-bouton" onClick={retour}>← {t("transcript.backToSessions")}</button>
        <span className="sion-transcript-date"><DateReunion debut={debut} fin={fin} /></span>
      </div>
      {resume && <div className="sion-transcript-onglets">
        <button type="button" aria-pressed={vue === "resume"} onClick={() => setChoix("resume")}>{t("transcript.summaryTab")}</button>
        <button type="button" aria-pressed={vue === "texte"} onClick={() => setChoix("texte")}>{t("transcript.title")}</button>
      </div>}
      {!resume && etat === "pret" && <p className="sion-transcript-note">
        {enCours ? t("transcript.summaryLater") : t("transcript.noSummary")}
      </p>}
      <div key={vue} ref={liste} className="sion-transcript-liste" onScroll={(e) => {
        const { scrollHeight, scrollTop, clientHeight } = e.currentTarget;
        suivre.current = scrollHeight - scrollTop - clientHeight < 24;
      }}>
        {vue === "resume" && resume ? <>
          {resume.partiel && <p className="sion-transcript-note">{t("transcript.summaryPartialHint")}</p>}
          <MarkdownRenderer content={resume.text} />
          <button type="button" className="sion-transcript-bouton" onClick={() => void copier()}>
            {copie ? t("transcript.summaryCopied") : t("transcript.copySummary")}
          </button>
        </> : phrases.length > 0 ? phrases.map((p) => (
          <div key={p.id} className="sion-transcript-segment">
            <span style={{ color: couleur(p.senderId) }}>{noms.get(p.senderId) || p.senderName}</span>
            <time>{heure(p.t0)}</time>
            <div className="sion-transcript-texte">{p.text}</div>
          </div>
        )) : <p className="sion-transcript-note" role="status">
          {etat === "charge" ? t("transcript.meetingLoading") : etat === "erreur" ? t("transcript.loadFailed") : t("transcript.sessionNoSegments")}
          {etat === "erreur" && <button type="button" className="sion-transcript-bouton" onClick={() => setEssai((n) => n + 1)}>{t("common.retry")}</button>}
        </p>}
      </div>
    </div>
  );
}

/**
 * Transcribed meetings of the displayed voice room (otherwise, of the current
 * call), with their summary. Everything is written by Sion on a computer.
 */
export function TranscriptPanel() {
  const { t } = useTranslation();
  const affiche = useAppStore((s) => s.activeChannel);
  const appel = useAppStore((s) => s.connectedVoiceChannel);
  const vocal = useMatrixStore((s) => (s.channels.some((c) => c.id === affiche && c.hasVoice) ? affiche : appel));
  const toutes = useTranscriptStore((s) => s.reunions);
  const reunions = useMemo(() => toutes.filter((r) => r.parent === vocal), [toutes, vocal]);
  const [ouverte, setOuverte] = useState<string | null>(null);

  // One after the other: each is read again and decrypted on the phone.
  const recentes = reunions.slice(0, RELUES_D_AVANCE).map((r) => r.salon).join(" ");
  useEffect(() => {
    let actif = true;
    void (async () => {
      for (const salon of recentes.split(" ").filter(Boolean)) {
        if (!actif) return;
        await chargerReunion(salon).catch((err) => console.warn("[Sion][transcribe] réunion illisible :", err));
      }
    })();
    return () => { actif = false; };
  }, [recentes]);

  const reunion = reunions.find((r) => r.salon === ouverte);
  if (reunion) return <Lecture key={reunion.salon} reunion={reunion} retour={() => setOuverte(null)} />;
  return (
    <div className="sion-transcript">
      <div className="sion-transcript-historique">
        {reunions.length === 0 && <p className="sion-transcript-note">{t("transcript.noMeetings")}</p>}
        {reunions.map((r) => <Ligne key={r.salon} reunion={r} ouvrir={() => setOuverte(r.salon)} />)}
      </div>
    </div>
  );
}
