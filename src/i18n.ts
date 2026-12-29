import i18n from "i18next";
import { initReactI18next } from "react-i18next";
import LanguageDetector from "i18next-browser-languagedetector";
import HttpBackend from "i18next-http-backend";

// Check if user has a saved language preference
let savedSettings: { state?: { language?: string } } = {};
try {
  const raw = localStorage.getItem("sion-settings");
  if (raw) savedSettings = JSON.parse(raw) as typeof savedSettings;
} catch {
  // A corrupt settings record must not prevent the login screen from loading.
}
const savedLang = savedSettings?.state?.language;

i18n
  .use(HttpBackend)
  .use(LanguageDetector)
  .use(initReactI18next)
  .init({
    lng: savedLang || undefined, // Use saved language, or let detector decide
    fallbackLng: "fr",
    supportedLngs: ["fr", "en"],
    // Strip the region code before matching: "fr-FR" / "fr-CA" → "fr".
    // navigator.language typically returns region-qualified codes on
    // Windows ("en-US", "fr-FR"), which wouldn't match our bare
    // "fr" / "en" supportedLngs without this.
    load: "languageOnly",
    nonExplicitSupportedLngs: true,
    debug: false,
    interpolation: {
      escapeValue: false,
    },
    backend: {
      loadPath: "/locales/{{lng}}/translation.json",
    },
    detection: {
      // Detection: the user's EXPLICIT choice (Zustand store `sion-settings`,
      // passed as `lng` above) wins. Otherwise follow the language of the
      // system. The detected result (`i18nextLng`) is NOT cached on purpose: an
      // old "en" would stick after a change of the system language.
      order: ["navigator", "htmlTag"],
      caches: [],
    },
  });

export default i18n;
