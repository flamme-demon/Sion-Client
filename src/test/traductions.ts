/** Vrais textes français, sans le chargement réseau de `src/i18n`. */
import i18next from "i18next";
import { initReactI18next } from "react-i18next";
import fr from "../../public/locales/fr/translation.json";

const i18n = i18next.createInstance();
void i18n.use(initReactI18next).init({
  lng: "fr", initAsync: false, resources: { fr: { translation: fr } }, interpolation: { escapeValue: false },
});
export default i18n;
