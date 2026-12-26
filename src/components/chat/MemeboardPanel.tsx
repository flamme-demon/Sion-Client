import { RecherchePanneau } from "./RecherchePanneau";
import { useCompteurPanneau } from "../layout/panneauxCompteurs";
import { MemeboardIcon } from "../icons";
import { ActionsCarteBoard } from "./ActionsCarteBoard";
import { ConfirmationSuppressionBoard } from "./ConfirmationSuppressionBoard";
// Memeboard: the grid of the memes of the room. The memes are imported from the
// desktop client (GPUI), which cuts and re-encodes them.
//
// A click makes the meme pop up for the whole voice room; here, inside Sion, in
// the foreground (`useMemePopStore`). The panel only shows previews: animated
// WebP.
import { useCallback, useEffect, useId, useMemo, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { useTranslation } from "react-i18next";
import { useSettingsStore } from "../../stores/useSettingsStore";
import {
  canSendMessage,
  findSoundboardRoom,
  getMemberPowerLevel,
} from "../../services/matrixService";
import { useMatrixStore } from "../../stores/useMatrixStore";
import {
  declencherMeme,
  delaiRestantMs,
  listMemes,
  modifierMeme,
  supprimerMeme,
  type MemeEntry,
} from "../../services/memeboardService";
import { EmojiGridPanel } from "./EmojiGridPanel";
import { ApercuMeme } from "./ApercuMeme";
import { buildTree, findNode, sortedChildren, parentPath, normaliserCategorie } from "../../utils/categories";
import { FiltreBoardCompact } from "./FiltreBoardCompact";
import {
  FOND_IMPORT_BOARD as FOND,
  CARTE_IMPORT_BOARD as CARTE,
  CHAMP_IMPORT_BOARD as CHAMP,
  styleBoutonImportBoard as styleBouton,
} from "./boardImportStyles";
import "./BoardPanel.css";
import { useContenuBoard } from "../../hooks/useContenuBoard";

/**
 * Height of the emoji picker, and margin between it and the button: the same as
 * when sending a sound.
 */
const EMOJI_PANNEAU_H = 300;
const EMOJI_PANNEAU_L = 320;
const EMOJI_ECART = 8;

/** Deleting someone else's meme: reserved to moderators, as elsewhere. */
const NIVEAU_MODERATION = 50;

/** Name and emoji of a meme, for the import as well as the edition. */
function ChampsNomEmoji({ nom, onNom, emoji, onEmoji }: {
  nom: string;
  onNom: (nom: string) => void;
  emoji: string;
  onEmoji: (emoji: string) => void;
}) {
  const { t } = useTranslation();
  const boutonEmoji = useRef<HTMLButtonElement>(null);
  const [selecteur, setSelecteur] = useState<{ left: number; top: number } | null>(null);

  // Same principle as when sending a sound: the picker has a fixed position, or
  // the scrolling window would crop it. It opens under the button, or above it
  // when room is short.
  const placerSelecteur = useCallback(() => {
    const r = boutonEmoji.current?.getBoundingClientRect();
    if (!r) return;
    const dessous = window.innerHeight - r.bottom - EMOJI_ECART >= EMOJI_PANNEAU_H;
    setSelecteur({
      left: Math.max(EMOJI_ECART, Math.min(r.left, window.innerWidth - EMOJI_PANNEAU_L - EMOJI_ECART)),
      top: dessous ? r.bottom + EMOJI_ECART : Math.max(EMOJI_ECART, r.top - EMOJI_PANNEAU_H - EMOJI_ECART),
    });
  }, []);
  const selecteurOuvert = selecteur !== null;
  useEffect(() => {
    if (!selecteurOuvert) return;
    window.addEventListener("scroll", placerSelecteur, true);
    window.addEventListener("resize", placerSelecteur);
    return () => {
      window.removeEventListener("scroll", placerSelecteur, true);
      window.removeEventListener("resize", placerSelecteur);
    };
  }, [selecteurOuvert, placerSelecteur]);

  return (
    <div style={{ display: 'flex', gap: 8 }}>
      <label style={{ flex: 1, fontSize: 12 }}>
        {t("channels.editName")}
        <input value={nom} maxLength={40} onChange={(e) => onNom(e.target.value)} style={CHAMP} />
      </label>
      <div style={{ fontSize: 12, display: 'flex', flexDirection: 'column' }}>
        {t("chat.emojiTab")}
        <div style={{ display: 'flex', gap: 4, alignItems: 'center' }}>
          <button
            ref={boutonEmoji}
            type="button"
            onClick={() => (selecteurOuvert ? setSelecteur(null) : placerSelecteur())}
            title={t("chat.emojiTab")}
            style={{
              width: 38, height: 36, borderRadius: 10, border: '1px solid var(--color-outline-variant)',
              background: 'var(--color-surface-container)', color: 'var(--color-on-surface)',
              fontSize: 20, cursor: 'pointer', display: 'flex', alignItems: 'center', justifyContent: 'center',
            }}
          >{emoji || '🎬'}</button>
          {emoji && (
            <button
              type="button"
              onClick={() => onEmoji("")}
              title={t("memeboard.emojiClear")}
              style={{ border: 'none', background: 'transparent', color: 'var(--color-on-surface-variant)', cursor: 'pointer', fontSize: 16, padding: 2 }}
            >×</button>
          )}
        </div>
      </div>

      {selecteur && (
        <>
          <div onClick={() => setSelecteur(null)} style={{ position: 'fixed', inset: 0, zIndex: 1001 }} />
          <div style={{
            position: 'fixed', left: selecteur.left, top: selecteur.top, width: EMOJI_PANNEAU_L, height: EMOJI_PANNEAU_H,
            zIndex: 1002, display: 'flex', flexDirection: 'column', overflow: 'hidden', borderRadius: 12,
            background: 'var(--color-surface-container-high)', border: '1px solid var(--color-outline-variant)',
            boxShadow: '0 4px 12px rgba(0,0,0,0.25)',
          }}>
            <EmojiGridPanel emojiSize={32} onPick={(e) => { onEmoji(e); setSelecteur(null); }} />
          </div>
        </>
      )}
    </div>
  );
}

/**
 * Editing a meme of the room: its name and its emoji. Neither the video nor the
 * identifier moves: an `m.replace`, as for a sound.
 */
function ChampCategorie({ valeur, onChange, categories }: { valeur: string; onChange: (v: string) => void; categories: string[] }) {
  const { t } = useTranslation();
  const suggestions = useId();
  return <label style={{ display: 'block', fontSize: 12 }}>
    {t("soundboard.category")}
    <input value={valeur} onChange={(e) => onChange(e.target.value)} list={suggestions}
      placeholder={t("memeboard.categoryPlaceholder")}
      style={{ ...CHAMP, marginTop: 4 }} />
    <datalist id={suggestions}>{categories.map((cat) => <option key={cat} value={cat} />)}</datalist>
  </label>;
}

function MemeEditModal({ meme, categories, onClose, onModifie }: { meme: MemeEntry; categories: string[]; onClose: () => void; onModifie: () => void }) {
  const { t } = useTranslation();
  const titreId = useId();
  const [nom, setNom] = useState(meme.label);
  const [emoji, setEmoji] = useState(meme.emoji ?? "");
  const [categorie, setCategorie] = useState(meme.category);
  const [occupe, setOccupe] = useState(false);
  const [erreur, setErreur] = useState<string | null>(null);
  const change = nom.trim() !== meme.label || (emoji || null) !== meme.emoji || normaliserCategorie(categorie) !== meme.category;
  const pret = !!nom.trim() && change && !occupe;

  const enregistrer = async () => {
    setOccupe(true);
    setErreur(null);
    try {
      await modifierMeme(meme.eventId, nom.trim(), emoji.trim() || null, normaliserCategorie(categorie));
      onModifie();
    } catch (err) {
      setErreur(`${t("memeboard.editError")} — ${String(err)}`);
      setOccupe(false);
    }
  };

  return createPortal(
    <div style={FOND} onClick={(e) => e.stopPropagation()} onWheel={(e) => e.stopPropagation()} onKeyDown={(e) => e.stopPropagation()}>
      <div style={{ ...CARTE, width: 420 }} role="dialog" aria-modal="true" aria-labelledby={titreId}>
        <div id={titreId} className="sion-titre" style={{ fontSize: 16, fontWeight: 700 }}>{t("memeboard.editTitle")}</div>
        <ChampsNomEmoji nom={nom} onNom={setNom} emoji={emoji} onEmoji={setEmoji} />
        <ChampCategorie valeur={categorie} onChange={setCategorie} categories={categories} />
        {erreur && <div style={{ fontSize: 12, color: 'var(--color-error)' }}>{erreur}</div>}
        <div style={{ display: 'flex', justifyContent: 'flex-end', gap: 8 }}>
          <button type="button" style={styleBouton(false)} onClick={onClose}>{t("common.cancel")}</button>
          <button type="button" style={styleBouton(true, pret)} disabled={!pret} onClick={() => void enregistrer()}>
            {occupe ? t("common.saving") : t("common.save")}
          </button>
        </div>
      </div>
    </div>,
    document.body,
  );
}

export function MemeboardPanel() {
  const { t } = useTranslation();
  const { elements: memes, salon: roomId, relire } = useContenuBoard(() => findSoundboardRoom("vocal"), listMemes, "memeboard");
  const [survolee, setSurvolee] = useState<string | null>(null);
  const [recherche, setRecherche] = useState("");
  const [aModifier, setAModifier] = useState<MemeEntry | null>(null);
  const [aSupprimer, setASupprimer] = useState<MemeEntry | null>(null);
  const [message, setMessage] = useState<string | null>(null);
  const actif = useSettingsStore((s) => s.memeboardEnabled);
  const setActif = useSettingsStore((s) => s.setMemeboardEnabled);
  const volume = useSettingsStore((s) => s.memeboardVolume);
  const setVolume = useSettingsStore((s) => s.setMemeboardVolume);
  const vue = useSettingsStore((s) => s.memeboardView);
  const setVue = useSettingsStore((s) => s.setMemeboardView);
  const compteurs = useSettingsStore((s) => s.memeboardPlayCounts);
  const incrementerLecture = useSettingsStore((s) => s.incrementMemeboardPlay);
  const categorie = useSettingsStore((s) => s.memeboardCategory);
  const setCategorie = useSettingsStore((s) => s.setMemeboardCategory);

  const annoncer = useCallback((texte: string) => {
    setMessage(texte);
    window.setTimeout(() => setMessage((m) => (m === texte ? null : m)), 4000);
  }, []);

  // The previews go through the core (sion-media URL), resolved once per meme.
  const [apercusRust, setApercusRust] = useState<Record<string, string>>({});
  useEffect(() => {
    const manquants = memes.map((m) => m.apercuMxc).filter((x): x is string => !!x && !(x in apercusRust));
    if (manquants.length === 0) return;
    let vivant = true;
    void import("../../services/matrixCore").then(async ({ urlMedia }) => {
      const paires = await Promise.all(manquants.map(async (mxc) => [mxc, await urlMedia(mxc).catch(() => null)] as const));
      const trouves = Object.fromEntries(paires.filter((p): p is readonly [string, string] => !!p[1]));
      if (vivant) setApercusRust((avant) => ({ ...avant, ...trouves }));
    });
    return () => { vivant = false; };
  }, [memes, apercusRust]);

  const currentUserId = useMatrixStore((s) => s.currentUserId);
  const moi = currentUserId || "";
  const peutEnvoyer = roomId ? canSendMessage(roomId) : false;
  const peutModerer = roomId && moi ? getMemberPowerLevel(roomId, moi) >= NIVEAU_MODERATION : false;
  // Same rights as editing a sound: whoever can write in the room. No new
  // window here, so it works on a phone too.
  const peutModifier = peutEnvoyer;

  const categories = useMemo(() => Array.from(new Set(memes.map((m) => m.category))).sort((a, b) => a.localeCompare(b)), [memes]);
  const arbre = useMemo(() => buildTree(categories), [categories]);
  const racines = sortedChildren(arbre);
  const noeud = vue === "all" ? findNode(arbre, categorie) : null;
  const ancre = !categorie ? null : noeud && noeud.children.size > 0 ? noeud : findNode(arbre, parentPath(categorie));
  const enfants = sortedChildren(ancre);
  const montrerSousCategories = vue === "all" && ancre && ancre.name !== "" && enfants.length > 0;
  const choisirCategorie = (cat: string | null) => { setVue("all"); setCategorie(cat); };

  const visibles = useMemo(() => {
    const q = recherche.trim().toLowerCase();
    const correspondants = q ? memes.filter((m) => m.label.toLowerCase().includes(q) || m.category.toLowerCase().includes(q)) : memes;
    if (vue !== "top") return correspondants.filter((m) => !categorie || m.category === categorie || m.category.startsWith(categorie + "/"));
    return correspondants
      .filter((m) => (compteurs[m.eventId] || 0) > 0)
      .sort((a, b) => (compteurs[b.eventId] || 0) - (compteurs[a.eventId] || 0) || a.label.localeCompare(b.label));
  }, [memes, recherche, vue, compteurs, categorie]);

  const lancer = async (meme: MemeEntry) => {
    if (!actif) return;
    try {
      if (!(await declencherMeme(meme))) {
        annoncer(t("memeboard.tooSoon", { s: Math.ceil(delaiRestantMs() / 1000) }));
      } else {
        incrementerLecture(meme.eventId);
      }
    } catch (err) {
      console.warn("[Sion][meme] lecture impossible", err);
      annoncer(t("memeboard.playError"));
    }
  };

  const supprimer = async (meme: MemeEntry) => {
    await supprimerMeme(meme.eventId);
    relire.current();
  };

  const bascule = (
    <button
      type="button"
      onClick={() => setActif(!actif)}
      aria-pressed={actif}
      aria-label={actif ? t("memeboard.disable") : t("memeboard.enable")}
      title={actif ? t("memeboard.disable") : t("memeboard.enable")}
      style={{
        flexShrink: 0, border: 'none', background: 'transparent', cursor: 'pointer', padding: 4,
        borderRadius: 8, display: 'flex', color: actif ? 'var(--color-on-surface)' : 'var(--color-error)',
      }}
    >
      <MemeboardIcon muted={!actif} size={18} />
    </button>
  );

  const reglageVolume = (
    <div style={{ display: 'flex', alignItems: 'center', gap: 6, minWidth: 0, flex: 1, color: 'var(--color-on-surface-variant)' }}>
      {bascule}
      <input
        type="range" min={0} max={1} step={0.05} value={volume}
        className="sion-range"
        disabled={!actif}
        onChange={(e) => setVolume(parseFloat(e.target.value))}
        aria-label={t("memeboard.volume")}
        title={t("memeboard.volume")}
        style={{
          minWidth: 0, flex: 1,
          opacity: actif ? 1 : 0.4, cursor: actif ? 'pointer' : 'not-allowed',
          '--sion-range-progress': `${Math.round(volume * 100)}%`,
        } as React.CSSProperties}
      />
      <span style={{ minWidth: 30, textAlign: 'right', fontSize: 11, opacity: actif ? 1 : 0.4 }}>{Math.round(volume * 100)}%</span>
    </div>
  );

  useCompteurPanneau("memeboard", memes.length);

  const champRecherche = <RecherchePanneau valeur={recherche} onChange={setRecherche} libelle={t("memeboard.search")} />;

  const filtre = (cle: string, texte: React.ReactNode, selectionne: boolean, onClick: () => void, titre?: string) =>
    <button key={cle} type="button" data-filter={cle} aria-pressed={selectionne} onClick={onClick} title={titre}
      style={{
        display: 'flex', alignItems: 'center', gap: 5, flexShrink: 0,
        padding: '5px 12px', borderRadius: 999, cursor: 'pointer',
        fontSize: 12, fontWeight: 600, fontFamily: 'inherit', whiteSpace: 'nowrap',
        border: selectionne ? '1px solid var(--color-primary)' : '1px solid var(--color-border)',
        background: selectionne ? 'var(--color-primary)' : 'transparent',
        color: selectionne ? 'var(--color-on-primary)' : 'var(--color-on-surface-variant)',
      }}>{texte}</button>;
  const ligneFiltres = { display: 'flex', gap: 8, padding: '0 16px 8px', flexShrink: 0, overflowX: 'auto' } as const;
  const defilerFiltres = (e: React.WheelEvent<HTMLDivElement>) => { if (e.deltaY !== 0) e.currentTarget.scrollLeft += e.deltaY; };

  return (
    <div className="memeboard-panel sion-board" data-prete={!!roomId}>
      <div className="sion-board-outils" onWheel={defilerFiltres}>
      {roomId && (
        <div className="sion-board-recherche">
          {champRecherche}
        </div>
      )}

      {roomId && (
        <div className="sb-pills sion-board-filtres-larges" style={ligneFiltres} onWheel={defilerFiltres}>
          {filtre("top", <><span aria-hidden="true">🔥</span>{t("soundboard.top")}</>, vue === "top",
            () => { setVue("top"); setCategorie(null); }, t("memeboard.topHint"))}
          {filtre("all", t("common.all"), vue === "all" && categorie === null, () => choisirCategorie(null))}
          {racines.map((cat) => filtre(cat.fullPath, cat.name, vue === "all" && !!categorie && (categorie === cat.fullPath || categorie.startsWith(cat.fullPath + "/")), () => choisirCategorie(cat.fullPath)))}
        </div>
      )}
      {roomId && montrerSousCategories && <div className="sb-pills sion-board-filtres-larges" style={ligneFiltres} onWheel={defilerFiltres}>
        {filtre("back", "‹", false, () => choisirCategorie(parentPath(ancre.fullPath)), t("common.back"))}
        {filtre("category-all", t("soundboard.allOf", { name: ancre.name }), categorie === ancre.fullPath, () => choisirCategorie(ancre.fullPath))}
        {enfants.map((cat) => filtre(cat.fullPath, cat.name, categorie === cat.fullPath, () => choisirCategorie(cat.fullPath)))}
      </div>}
      {roomId && <FiltreBoardCompact arbre={arbre} mode={vue} categorie={categorie}
        toutes={t("common.all")} libelle={t("soundboard.category")}
        onChange={(mode, cat) => { setVue(mode); setCategorie(cat); }} />}
      </div>

      {message && (
        <div className="sion-board-message">
          {message}
        </div>
      )}

      {!roomId ? (
        <div className="sion-board-vide" style={{ padding: 20, fontSize: 12, color: 'var(--color-outline)', textAlign: 'center' }}>{t("soundboard.notCreated")}</div>
      ) : visibles.length === 0 ? (
        <div className="sion-board-vide" style={{ padding: 20, fontSize: 12, color: 'var(--color-outline)', textAlign: 'center' }}>
          {memes.length === 0 ? t("memeboard.empty")
            : vue === "top" && !recherche.trim()
              ? t("memeboard.noTop")
              : t("memeboard.noMatch")}
        </div>
      ) : (
        <div className="sion-board-contenu memeboard-grid" onWheel={(e) => {
          if (getComputedStyle(e.currentTarget).overflowY === "hidden") defilerFiltres(e);
        }}>
          {visibles.map((m) => {
            const apercu = m.apercuMxc ? ((apercusRust[m.apercuMxc] ?? null)) : null;
            const peutSupprimer = m.senderId === moi || peutModerer;
            return (
              <div
                key={m.eventId}
                className="meme-tuile sion-carte-board"
                onClick={() => void lancer(m)}
                title={actif ? m.label : t("memeboard.disabledHint")}
                style={{
                  position: 'relative', cursor: actif ? 'pointer' : 'not-allowed',
                  border: 'none', background: 'var(--sion-fond-carte-board)',
                  opacity: actif ? 1 : 0.45, transition: 'background 120ms',
                }}
                onMouseEnter={(e) => {
                  e.currentTarget.style.background = 'var(--color-surface-container-high)';
                  setSurvolee(m.eventId);
                }}
                onMouseLeave={(e) => {
                  e.currentTarget.style.background = 'var(--sion-fond-carte-board)';
                  setSurvolee((id) => (id === m.eventId ? null : id));
                }}
              >
                <div className="sion-board-visuel">
                  {apercu
                    ? <ApercuMeme src={apercu} anime={survolee === m.eventId} />
                    : (m.emoji || '🎬')}
                </div>
                <div className="sion-board-description">
                <div className="sion-carte-board-nom">
                  {m.emoji ? `${m.emoji} ` : ''}{m.label}
                </div>
                <div className="meme-categorie sion-carte-board-categorie">
                  {m.category.replace(/\//g, " · ")}
                </div>
                </div>
                <ActionsCarteBoard
                  modifier={peutModifier ? { libelle: t("memeboard.edit"), onClick: () => setAModifier(m) } : undefined}
                  supprimer={peutSupprimer ? { libelle: t("common.delete"), onClick: () => setASupprimer(m) } : undefined}
                />
              </div>
            );
          })}
        </div>
      )}

      {roomId && (
        <div className="sion-pied-panneau" style={{
          padding: '8px 16px', marginTop: 'auto', flexShrink: 0,
          display: 'flex', alignItems: 'center', gap: 8, fontSize: 11, color: 'var(--color-on-surface-variant)',
        }}>
          {reglageVolume}
        </div>
      )}

      {aSupprimer && (
        <ConfirmationSuppressionBoard
          titre={t("memeboard.deleteTitle")}
          description={t("memeboard.deleteConfirm", { label: aSupprimer.label })}
          messageErreur={t("memeboard.deleteError")}
          onConfirmer={() => supprimer(aSupprimer)}
          onFermer={() => setASupprimer(null)}
        />
      )}

      {aModifier && (
        <MemeEditModal
          meme={aModifier}
          categories={categories}
          onClose={() => setAModifier(null)}
          onModifie={() => { setAModifier(null); relire.current(); }}
        />
      )}
    </div>
  );
}
