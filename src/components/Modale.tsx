import type { ButtonHTMLAttributes, CSSProperties, InputHTMLAttributes, ReactNode } from "react";

/** Centred dialog over a dark backdrop. A click outside closes it. */
export function Modale({ titre, onFermer, largeur = 360, hauteurMax, serree = false, zIndex = 9999, children }: {
  titre: ReactNode;
  onFermer: () => void;
  largeur?: number;
  /** Set when the content is a list: it scrolls inside the dialog. */
  hauteurMax?: string;
  /** Tighter margins for a small screen. */
  serree?: boolean;
  zIndex?: number;
  children: ReactNode;
}) {
  return (
    <div
      onClick={onFermer}
      style={{
        position: 'fixed',
        inset: 0,
        background: 'rgba(0,0,0,0.5)',
        display: 'flex',
        alignItems: 'center',
        justifyContent: 'center',
        zIndex,
      }}
    >
      <div
        onClick={(e) => e.stopPropagation()}
        style={{
          background: 'var(--color-surface-container)',
          borderRadius: 24,
          padding: serree ? '24px 20px 16px 20px' : '28px 28px 20px 28px',
          maxWidth: largeur,
          width: '90%',
          boxShadow: '0 8px 32px rgba(0,0,0,0.3)',
          ...(hauteurMax && { maxHeight: hauteurMax, display: 'flex', flexDirection: 'column' }),
        }}
      >
        <div style={{ fontSize: 18, fontWeight: 600, color: 'var(--color-on-surface)', marginBottom: 16 }}>
          {titre}
        </div>
        {children}
      </div>
    </div>
  );
}

/** Row of buttons at the bottom of a [`Modale`]. */
export function ActionsModale({ children, style }: { children: ReactNode; style?: CSSProperties }) {
  return <div style={{ display: 'flex', gap: 8, justifyContent: 'flex-end', ...style }}>{children}</div>;
}

const TONS = {
  neutre: { background: 'var(--color-surface-container-high)', color: 'var(--color-on-surface)' },
  principal: { background: 'var(--color-primary)', color: 'var(--color-on-primary)' },
  danger: { background: 'var(--color-error)', color: 'var(--color-on-error)' },
};

export function BoutonModale({ ton = "neutre", ...props }: ButtonHTMLAttributes<HTMLButtonElement> & { ton?: keyof typeof TONS }) {
  return (
    <button
      type="button"
      {...props}
      style={{
        padding: '10px 20px',
        borderRadius: 20,
        border: 'none',
        cursor: props.disabled ? 'not-allowed' : 'pointer',
        fontSize: 14,
        fontWeight: 500,
        fontFamily: 'inherit',
        transition: 'background 200ms',
        opacity: props.disabled ? 0.5 : 1,
        ...TONS[ton],
      }}
    />
  );
}

/** One of the exclusive choices shown side by side in a dialog. */
export function ChoixModale({ actif, onClick, children }: { actif: boolean; onClick: () => void; children: ReactNode }) {
  return (
    <button
      type="button"
      aria-pressed={actif}
      onClick={onClick}
      style={{
        flex: 1,
        padding: '10px 16px',
        borderRadius: 20,
        border: 'none',
        cursor: 'pointer',
        fontSize: 13,
        fontWeight: 500,
        fontFamily: 'inherit',
        background: actif ? 'var(--color-primary)' : 'var(--color-surface-container-high)',
        color: actif ? 'var(--color-on-primary)' : 'var(--color-on-surface-variant)',
        transition: 'all 200ms',
      }}
    >
      {children}
    </button>
  );
}

export function ChampModale(props: InputHTMLAttributes<HTMLInputElement>) {
  return (
    <input
      {...props}
      style={{
        width: '100%',
        padding: '12px 16px',
        borderRadius: 16,
        border: '2px solid var(--color-outline-variant)',
        background: 'var(--color-surface-container-high)',
        color: 'var(--color-on-surface)',
        fontSize: 14,
        fontFamily: 'inherit',
        outline: 'none',
        marginBottom: 16,
        boxSizing: 'border-box',
      }}
    />
  );
}
