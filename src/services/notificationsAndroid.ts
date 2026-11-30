import { useMatrixStore } from "../stores/useMatrixStore";
import { useSettingsStore } from "../stores/useSettingsStore";
import { SUR_ANDROID } from "../utils/plateforme";

interface PontNotifications {
  saveRoomInfo?(id: string, nom: string, mp: boolean): void;
  setNotificationMode?(mode: string): void;
}

/** Le moteur Rust annonce la connexion avant la liste des salons. Une
 * copie faite seulement à la connexion laissait donc le service Android
 * sans aucun MP, qu'il filtrait ensuite en mode « Mentions » ou « Minimal ».
 * Garde les informations à jour pendant toute la session. */
export function synchroniserNotificationsAndroid(): () => void {
  if (!SUR_ANDROID) return () => {};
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
