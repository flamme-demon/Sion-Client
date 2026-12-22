const TRACES = {
  cadenas: "M5 11h14a2 2 0 0 1 2 2v7a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-7a2 2 0 0 1 2-2zM7 11V7a5 5 0 0 1 10 0v4",
  cle: "M21 2l-9.6 9.6M15.5 7.5l3 3L22 7l-3-3M7.5 10.5a5 5 0 1 0 0 10 5 5 0 0 0 0-10z",
  ecran: "M4 3h16a2 2 0 0 1 2 2v10a2 2 0 0 1-2 2H4a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2zM8 21h8M12 17v4",
  interdit: "M12 21a9 9 0 1 0 0-18 9 9 0 0 0 0 18zM5.6 5.6l12.8 12.8",
  sortie: "M9 21H5a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h4M16 17l5-5-5-5M21 12H9",
} as const;

function Trace({ d, taille }: { d: string; taille: number }) {
  return (
    <svg aria-hidden="true" width={taille} height={taille} viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round">
      <path d={d} />
    </svg>
  );
}

/** Une ligne de « Mon compte » : elle déplie son contenu juste dessous. */
export function LigneCompte({ icone, titre, aide, valeur, ouvert, onClick }: {
  icone: keyof typeof TRACES;
  titre: string;
  aide?: string;
  valeur?: number;
  ouvert: boolean;
  onClick: () => void;
}) {
  return (
    <button type="button" className="sion-compte-ligne" aria-expanded={ouvert} onClick={onClick}>
      <Trace d={TRACES[icone]} taille={18} />
      <span>{titre}{aide && <small>{aide}</small>}</span>
      {valeur !== undefined && <span className="sion-compte-valeur">{valeur}</span>}
      <Trace d="m9 18 6-6-6-6" taille={16} />
    </button>
  );
}
