import { useEffect, useRef } from "react";
import i18n from "../i18n";
import { useMatrixStore } from "../stores/useMatrixStore";

interface PontValidation { setAttenteValidation?(attente: boolean): void }

/**
 * "Your account is approved", with Sion in the background or closed. Closed,
 * the Android service receives the notice: it must know that it was awaited. In
 * the background, the interface notifies by itself.
 */
export function useAvisValidation(connecte: boolean, enAttente: boolean): void {
  const attendait = useRef(false);
  useEffect(() => {
    (window as unknown as { __SION__?: PontValidation }).__SION__?.setAttenteValidation?.(connecte && enAttente);
    const valide = attendait.current && connecte && !enAttente;
    attendait.current = connecte && enAttente;
    if (!valide) return;
    void import("../services/notificationsMessages").then((notif) => {
      if (notif.utilisateurPresent()) return;
      const salons = useMatrixStore.getState().channels;
      const salon = (salons.find((c) => c.isDM) ?? salons.find((c) => !c.isSpace))?.id;
      if (!salon) return;
      void notif.envoyerNotification({ titre: i18n.t("bienvenue.noticeTitle"), corps: i18n.t("bienvenue.noticeText"), salon });
    });
  }, [connecte, enAttente]);
}
