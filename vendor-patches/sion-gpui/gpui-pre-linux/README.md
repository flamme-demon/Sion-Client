# Patchs Sion sur `gpui-pre-linux` 0.3.15

| Patch | Sujet | Statut amont |
|---|---|---|
| `0001-coller-des-fichiers.patch` | Wayland et X11 lisent d'abord la liste de fichiers du presse-papiers (`text/uri-list`, `x-special/gnome-copied-files`, `application/x-kde4-urilist`) avant la vignette ou le texte ; Wayland accepte aussi `text/plain` | Absent en amont (Windows renvoie déjà `ClipboardEntry::ExternalPaths`) |
| `0002-journal-des-liens-ouverts-en-test.patch` | `SION_GPUI_TEST_OPEN_URL_LOG=<fichier>` : `open_uri` consigne l'adresse au lieu de lancer un navigateur | Outil de test Sion |

La liste copiée par un gestionnaire de fichiers arrive comme texte `file://…` ;
`composer::file_uris` la valide (fichiers locaux absolus seulement) avant de les
joindre au message.
