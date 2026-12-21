/** Pièces des écrans de connexion, d'inscription et d'attente. */
import { useId, type InputHTMLAttributes, type ReactNode } from "react";
import { useTranslation } from "react-i18next";
import { reglesMotDePasse, type PolitiqueMotDePasse } from "../../services/entree";
import { useSettingsStore } from "../../stores/useSettingsStore";
import "./entree.css";

const TRACES = {
  cle: "M21 2l-9.6 9.6M15.5 7.5l3 3L22 7l-3-3M7.5 10.5a5 5 0 1 0 0 10 5 5 0 0 0 0-10z",
  personne: "M16 21v-2a4 4 0 0 0-4-4H6a4 4 0 0 0-4 4v2M9 11a4 4 0 1 0 0-8 4 4 0 0 0 0 8zM19 8v6M22 11h-6",
  courriel: "M4 4h16a2 2 0 0 1 2 2v12a2 2 0 0 1-2 2H4a2 2 0 0 1-2-2V6a2 2 0 0 1 2-2zM22 6l-10 7L2 6",
  bouclier: "M12 22s8-4 8-10V5l-8-3-8 3v7c0 6 8 10 8 10z",
  globe: "M12 22a10 10 0 1 0 0-20 10 10 0 0 0 0 20zM2 12h20M12 2a15 15 0 0 1 0 20M12 2a15 15 0 0 0 0 20",
  sablier: "M6 2h12M6 22h12M7 2v4a5 5 0 0 0 10 0V2M7 22v-4a5 5 0 0 1 10 0v4",
  interdit: "M12 22a10 10 0 1 0 0-20 10 10 0 0 0 0 20zM5 5l14 14",
  coupe: "M1 1l22 22M16.7 11.1A11 11 0 0 1 19 12.6M5 12.6a11 11 0 0 1 5.2-2.4M10.7 5.1A16 16 0 0 1 22.6 9M1.4 9a16 16 0 0 1 4.7-2.9M8.5 16.1a6 6 0 0 1 7 0M12 20h.01",
  coche: "M4 12l5 5L20 6",
  rond: "M12 19a7 7 0 1 0 0-14 7 7 0 0 0 0 14z",
  qr: "M3 3h7v7H3zM14 3h7v7h-7zM3 14h7v7H3zM14 14h3v3h-3zM20 14v3M14 20h3M20 20h1",
} as const;
export type NomIcone = keyof typeof TRACES;

export function Icone({ nom, taille = 22, epaisseur = 2 }: { nom: NomIcone; taille?: number; epaisseur?: number }) {
  return (
    <svg aria-hidden="true" width={taille} height={taille} viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth={epaisseur} strokeLinecap="round" strokeLinejoin="round">
      <path d={TRACES[nom]} />
    </svg>
  );
}

/** Colonne commune : langue toujours accessible, mascotte sur grand écran. */
export function CadreEntree({ logo = false, children }: { logo?: boolean; children: ReactNode }) {
  const { t } = useTranslation();
  const langue = useSettingsStore((s) => s.language);
  return (
    <div className="sion-entree">
      <div className="sion-entree-mascotte" />
      <main className="sion-entree-principal">
        <div className="sion-entree-colonne">
          <div className="sion-entree-barre">
            {logo && <img src="/branding/logo-texte.webp" alt="Sion" />}
            <label className="sion-entree-langue">
              <Icone nom="globe" taille={14} />
              <select aria-label={t("entry.language")} value={langue} onChange={(e) => useSettingsStore.getState().setLanguage(e.target.value)}>
                <option value="fr">FR</option>
                <option value="en">EN</option>
                <option value="">{t("entry.languageAuto")}</option>
              </select>
            </label>
          </div>
          {children}
        </div>
      </main>
    </div>
  );
}

export function Titre({ titre, texte }: { titre: string; texte: string }) {
  return (
    <div>
      <h1>{titre}</h1>
      <p className="sion-entree-doux" style={{ marginTop: 4 }}>{texte}</p>
    </div>
  );
}

export function Etapes({ noms, courante }: { noms: string[]; courante: number }) {
  const { t } = useTranslation();
  return (
    <ol className="sion-entree-etapes" aria-label={t("entry.steps.label")}>
      {noms.map((nom, i) => (
        <li key={nom} data-faite={i <= courante || undefined} aria-current={i === courante ? "step" : undefined}>{nom}</li>
      ))}
    </ol>
  );
}

export type Aide = { texte: string; ton?: "erreur" | "bon" };

/** Champ nommé, avec ce qui l'entoure et sa ligne d'aide. */
export function Champ({ nom, avant, apres, aide, refuse = false, children, ...champ }: {
  nom: string;
  avant?: ReactNode;
  apres?: ReactNode;
  aide?: Aide;
  refuse?: boolean;
  children?: ReactNode;
} & InputHTMLAttributes<HTMLInputElement>) {
  const id = useId();
  return (
    <div className="sion-entree-groupe">
      <label htmlFor={id}>{nom}</label>
      <div className="sion-entree-champ" data-refuse={refuse || undefined}>
        {avant}
        <input
          id={id}
          autoCapitalize="none"
          autoCorrect="off"
          spellCheck={false}
          aria-invalid={refuse}
          aria-describedby={aide ? `${id}-aide` : undefined}
          {...champ}
        />
        {apres}
      </div>
      {aide && <span id={`${id}-aide`} role="status" className="sion-entree-aide" data-ton={aide.ton}>{aide.texte}</span>}
      {children}
    </div>
  );
}

/** Règles d'un nouveau mot de passe, cochées au fil de la frappe. */
export function ReglesMotDePasse({ politique, motDePasse }: { politique: PolitiqueMotDePasse; motDePasse: string }) {
  const { t } = useTranslation();
  return (
    <ul className="sion-entree-regles" aria-label={t("entry.passwordRules")}>
      {reglesMotDePasse(politique, motDePasse).map((r) => (
        <li key={r.texte} data-ok={r.ok || undefined}><Icone nom={r.ok ? "coche" : "rond"} taille={14} epaisseur={3} />{r.texte}</li>
      ))}
    </ul>
  );
}

/** Icône, titre et texte ; sur fond plein quand c'est un message. */
export function Message({ icone, titre, texte, ton }: { icone: NomIcone; titre: string; texte: string; ton?: "neutre" | "erreur" }) {
  return (
    <div className="sion-entree-message" data-ton={ton} role={ton === "erreur" ? "alert" : undefined}>
      <Icone nom={icone} />
      <div><strong>{titre}</strong><span>{texte}</span></div>
    </div>
  );
}

/** Refus du serveur, au-dessus du bouton qui l'a provoqué. */
export function Refus({ texte }: { texte: string | null }) {
  if (!texte) return null;
  return (
    <div className="sion-entree-message" data-ton="erreur" role="alert">
      <Icone nom="interdit" />
      <div><span>{texte}</span></div>
    </div>
  );
}

/** Écran d'attente : ce que la personne doit faire ailleurs. */
export function Attente({ icone, titre, texte, note, action, autre }: {
  icone: NomIcone;
  titre: string;
  texte: string;
  note?: Aide;
  action: { nom: string; faire: () => void; actif?: boolean };
  autre: { nom: string; faire: () => void };
}) {
  return (
    <>
      <div className="sion-entree-attente" role="status">
        <span><Icone nom={icone} taille={30} /></span>
        <h1>{titre}</h1>
        <p className="sion-entree-doux">{texte}</p>
      </div>
      <div className="sion-entree-pile">
        <button type="button" className="sion-entree-bouton" disabled={action.actif === false} onClick={action.faire}>{action.nom}</button>
        {note && <span role="status" className="sion-entree-aide" data-ton={note.ton}>{note.texte}</span>}
      </div>
      <div><button type="button" className="sion-entree-lien" onClick={autre.faire}>{autre.nom}</button></div>
    </>
  );
}
