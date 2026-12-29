import { useMatrixStore } from "../stores/useMatrixStore";
import { useSettingsStore } from "../stores/useSettingsStore";

interface PontNotifications {
  saveRoomInfo?(id: string, nom: string, mp: boolean): void;
  setNotificationMode?(mode: string): void;
}

/**
 * The core announces the connection before the list of the rooms. A copy made
 * only at the connection would therefore leave the Android service without any
 * direct message, which it would then filter out in the "Mentions" or "Minimal"
 * mode. Keeps the information up to date during the whole session.
 */
export function synchroniserNotificationsAndroid(): () => void {
  const pont = (window as unknown as { __SION__?: PontNotifications }).__SION__;
  if (!pont) return () => {};

  const transmis = new Map<string, { nom: string; mp: boolean }>();
  const transmettreSalons = () => {
    for (const salon of useMatrixStore.getState().channels) {
      const mp = salon.isDM ?? false;
      const avant = transmis.get(salon.id);
      if (avant?.nom === salon.name && avant.mp === mp) continue;
      pont.saveRoomInfo?.(salon.id, salon.name, mp);
      transmis.set(salon.id, { nom: salon.name, mp });
    }
  };
  const transmettreMode = () => {
    pont.setNotificationMode?.(useSettingsStore.getState().notificationMode);
  };

  transmettreSalons();
  transmettreMode();
  const arreterSalons = useMatrixStore.subscribe((etat, avant) => {
    if (etat.channels !== avant.channels) transmettreSalons();
  });
  const arreterMode = useSettingsStore.subscribe((etat, avant) => {
    if (etat.notificationMode !== avant.notificationMode) transmettreMode();
  });
  return () => {
    arreterSalons();
    arreterMode();
  };
}
