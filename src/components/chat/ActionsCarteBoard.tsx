import { PencilIcon, TrashIcon } from "../icons";

interface ActionCarte {
  libelle: string;
  onClick: () => void;
}

/**
 * Both boards share the same layout; the rights are still decided by each
 * panel. The actions do not start the playback of the card.
 */
export function ActionsCarteBoard({ modifier, supprimer }: {
  modifier?: ActionCarte;
  supprimer?: ActionCarte;
}) {
  if (!modifier && !supprimer) return null;
  return (
    <div className="sion-actions-carte-board">
      {modifier && (
        <button type="button" data-action="modifier" className="sion-action-carte-modifier"
          aria-label={modifier.libelle} title={modifier.libelle}
          onClick={(e) => { e.stopPropagation(); modifier.onClick(); }}>
          <PencilIcon className="size-3.5 fill-current" />
        </button>
      )}
      {supprimer && (
        <button type="button" data-action="supprimer" className="sion-action-carte-supprimer"
          aria-label={supprimer.libelle} title={supprimer.libelle}
          onClick={(e) => { e.stopPropagation(); supprimer.onClick(); }}>
          <TrashIcon className="size-3.5 fill-current" />
        </button>
      )}
    </div>
  );
}
