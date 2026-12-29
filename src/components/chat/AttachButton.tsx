import { useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { PaperclipIcon, FileIcon, PollIcon } from "../icons";
import { useAppStore } from "../../stores/useAppStore";
import { PollCreateModal } from "./PollCreateModal";

export function AttachButton({ action = "menu", disabled = false }: { action?: "menu" | "file" | "poll"; disabled?: boolean }) {
  const { t } = useTranslation();
  const inputRef = useRef<HTMLInputElement>(null);
  const addPendingFile = useAppStore((s) => s.addPendingFile);
  const activeChannel = useAppStore((s) => s.activeChannel);
  const [menuOpen, setMenuOpen] = useState(false);
  const [showPoll, setShowPoll] = useState(false);
  const menu = action === "menu";
  const label = t(action === "poll" ? "poll.menuItem" : "chat.attachFile");
  const buttonDisabled = disabled || (action === "poll" && !activeChannel);

  const ouvrir = () => {
    if (action === "file") inputRef.current?.click();
    else if (action === "poll") setShowPoll(true);
    else setMenuOpen((o) => !o);
  };

  const handleChange = (e: React.ChangeEvent<HTMLInputElement>) => {
    const files = e.target.files;
    if (!files) return;
    for (const file of Array.from(files)) addPendingFile(file);
    if (inputRef.current) inputRef.current.value = "";
  };

  const itemStyle: React.CSSProperties = {
    display: 'flex', alignItems: 'center', gap: 10, width: '100%', textAlign: 'left',
    border: 'none', background: 'transparent', cursor: 'pointer', borderRadius: 8,
    padding: '8px 12px', fontSize: 13, fontFamily: 'inherit', color: 'var(--color-on-surface)',
  };

  return (
    <>
      <div
        style={{ position: 'relative', display: 'flex' }}
        onMouseEnter={() => { if (menu && !disabled) setMenuOpen(true); }}
        onMouseLeave={() => setMenuOpen(false)}
      >
        <button
          type="button"
          disabled={buttonDisabled}
          aria-label={label}
          aria-expanded={menu ? menuOpen : undefined}
          onClick={ouvrir}
          style={{ background: 'transparent', border: 'none', cursor: buttonDisabled ? 'default' : 'pointer', opacity: buttonDisabled ? 0.4 : 1, padding: menu ? 10 : 7, display: 'flex', alignItems: 'center', justifyContent: 'center', borderRadius: menu ? '50%' : 8, color: 'var(--color-on-surface-variant)', transition: 'background 200ms' }}
          title={label}
        >
          {action === "poll" ? <PollIcon /> : <PaperclipIcon />}
        </button>
        {(menu || action === "file") && <input ref={inputRef} type="file" multiple style={{ display: 'none' }} onChange={handleChange} />}

        {menuOpen && (
          // paddingBottom acts as an invisible bridge so the cursor can travel from
          // the paperclip into the menu without crossing a gap that closes it.
          <div style={{ position: 'absolute', bottom: '100%', left: 0, paddingBottom: 8, zIndex: 51 }}>
            <div style={{ background: 'var(--color-surface-container-high)', border: '1px solid var(--color-outline-variant)', borderRadius: 12, padding: 6, minWidth: 190, boxShadow: '0 6px 20px rgba(0,0,0,0.4)' }}>
              <button type="button" style={itemStyle}
                onMouseEnter={(e) => { e.currentTarget.style.background = 'var(--color-surface-container-highest)'; }}
                onMouseLeave={(e) => { e.currentTarget.style.background = 'transparent'; }}
                onClick={() => { setMenuOpen(false); inputRef.current?.click(); }}>
                <FileIcon /> {t("common.file")}
              </button>
              <button type="button" style={itemStyle} disabled={!activeChannel}
                onMouseEnter={(e) => { e.currentTarget.style.background = 'var(--color-surface-container-highest)'; }}
                onMouseLeave={(e) => { e.currentTarget.style.background = 'transparent'; }}
                onClick={() => { setMenuOpen(false); setShowPoll(true); }}>
                <PollIcon /> {t("poll.menuItem")}
              </button>
            </div>
          </div>
        )}
      </div>

      {/* OUTSIDE the hover block, and that is the whole point. These windows
          have a full screen background: rendered inside it, the whole screen
          became "the paperclip". The menu opened again at the slightest move
          over the window, then never closed, since the pointer never left it,
          and stayed over the preview of the imported file. */}
      {showPoll && activeChannel && <PollCreateModal roomId={activeChannel} onClose={() => setShowPoll(false)} />}
    </>
  );
}
