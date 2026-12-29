# Sion — `cosmic-text` 0.19.0

GPUI met le texte en forme avec cosmic-text sous Linux (pas sous Windows, qui
passe par DirectWrite).

## `0001-repli-sans-police-borne.patch` — `src/shape.rs`, `src/font/`

Quand un caractère manque dans la police demandée, cosmic-text essaie d'abord
les replis prévus pour l'écriture, puis les replis communs. S'il manque
encore, il essaie toutes les polices du système de la même graisse (« TODO: do
not evaluate fonts more than once! » en amont). Chaque police essayée reste
chargée jusqu'à la fin du processus : fichier projeté en mémoire et tables de
mise en forme.

Un seul caractère qu'aucune police ne dessine suffit donc à tout charger :

- session réelle (17/12) : 245 fichiers de police projetés, 31 Mo de RSS pour
  ces fichiers et 5,9 Mo de tas Rust pour cosmic-text et harfrust ;
- test isolé (`cosmic_fallback`, texte gras avec U+0378) : 2 → 930 fichiers
  projetés, puis 14 ms à chaque nouvelle mise en page du même caractère.

Le patch :

1. retient le texte des grappes restées sans police après un balayage complet
   (`FontSystem::no_font_clusters`), et saute ce balayage quand toutes les
   grappes manquantes y sont déjà ;
2. retient les polices que le balayage complet a trouvées
   (`FontSystem::exhaustive_hits`) et les essaie en premier la fois suivante :
   sans cela, l'étape 3 ferait recharger à chaque mise en page toutes les
   polices placées avant la bonne ;
3. libère les polices chargées par le balayage complet qui n'ont rien dessiné :
   retrait du cache et fermeture de la projection du fichier (`fontdb`
   `make_face_data_unshared`) si aucune autre graisse ne l'utilise ;
4. vide ces deux listes quand la base de polices change (`db_mut`), puisqu'une
   police ajoutée peut dessiner une grappe ;
5. ajoute `FontSystem::loaded_font_count()` et `font_load_count()` pour le test.

Le balayage parcourt toutes les faces de la base, toutes graisses confondues :
une grappe sans police en gras n'en a pas non plus en maigre, d'où une clé sur
le seul texte de la grappe.

Mesure avec le patch, même test : 2 → 6 → 6 fichiers projetés, et 0,6 ms au
lieu de 14 ms pour la mise en page suivante. Sur ce poste, U+1BC00 est trouvé
après 80 polices et U+E0A0 après 104 : une seule police est gardée à chaque
fois, et la mise en page suivante n'en charge aucune. Le premier balayage reste
fait une fois par grappe (~150 ms quand aucune police ne convient). Le rendu ne
change pas : un caractère sans police reste dessiné avec le glyphe manquant.

Test : `bash build-scripts/run-gpui.sh --test cosmic_fallback`.

Statut amont : défaut connu, non corrigé dans la branche principale de
pop-os/cosmic-text au 17/12/2026 ; à proposer.
