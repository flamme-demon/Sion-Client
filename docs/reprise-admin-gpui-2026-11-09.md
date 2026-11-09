# Point de reprise avant relance Codex — 9 novembre 2026

**Complément après reprise : le lot décrit ci-dessous a depuis passé les
contrôles dev.** 79 tests réussis, 2 ignorés, 774 clés FR/EN ; deux parcours
admin 8/1 512 comptes, accès non-admin/réduit et régression du lecteur réussis.
Formulaires ajustés au contenu, contrôles de sélection contrastés, groupes
de salons dans l'ordre Tauri, confirmation rouge corrigée. Le helper local
`admin_button` expose les bornes des contrôles uniquement sur les fixtures ;
Échap quitte d'abord le plein écran. Voir `suivi-gpui.md` pour l'état courant.
Les points « à tester » ci-dessous sont le relevé historique avant la relance,
pas le bilan actuel. Pas de nouvelle release ni d'essai sur le serveur réel.

Branche `feat/gpui-interface`, dernier commit `210bc6b`.
Le portage reste l'objectif : même design, modularité et fonctions que Tauri
2.0.2. L'utilisateur a explicitement repris l'administration à l'autre agent
et nous en confie maintenant la réalisation. Aucun sous-agent lancé.

## Configuration demandée par l'utilisateur

Les trois clés suivantes ont été ajoutées et vérifiées dans
`/home/flamme/.codex/config.toml`, en préservant le reste du fichier :

```toml
approval_policy = "on-request"
sandbox_mode = "workspace-write"
approvals_reviewer = "auto_review"
```

Sauvegarde privée :
`/home/flamme/.codex/config.toml.backup-20261109-181849`.
Le CLI installé, `codex-cli 0.167.0`, accepte ces clés via `features list`.
La revue automatique concerne les demandes éligibles ; ce réglage ne supprime
pas le bac à sable et ne modifie pas rétroactivement les contraintes de cette
session. L'utilisateur relance Codex pour reprendre ensuite.

## Déjà livré avant ce lot

- `d6198e5` : lecteur vidéo du message, aperçu silencieux, pause/recherche,
  volume, plein écran, mini, erreurs et annulations. 75 tests, deux parcours
  graphiques intégrés/externe, régressions du chat et atlas vérifiés.
- Release de ce code : `sion-gpui/target-release/release/sion-gpui`, reconstruite
  vers 15 h 45, archive `dist/gpui/sion-gpui-linux-x86_64.tar.gz` vers 15 h 49.
  Paquet déplacé, ouverture/fermeture sur profil vide et module optimisé vérifiés.
- `210bc6b` : dev optimisé. Sion niveau 1/incrémental, dépendances niveau 2,
  audio natif niveau 3, LTO `off`. Première préparation 17 min 41 ; petite
  reconstruction après ajout du journal « mode développement » en 7,59 s.
- Conserver **4 tâches Cargo / 4 cœurs**, nice 15, MemoryHigh 6G, MemoryMax 12G,
  IOWeight 10 ; une tâche lourde à la fois. Ne pas relancer le client réel,
  utiliser compte/micro/son réels ou modifier KDE pour les tests.

## Lot admin actuel : écrit et compilé, encore à tester

Le brouillon non compilable de l'autre agent est conservé dans
`/tmp/sion-admin-menu-other-agent-draft.rs`. Son chemin a été réécrit en vrai
module `sion-gpui/src/ui/admin_menu.rs` lié à GPUI 0.2.2.

- Panneau indépendant de 280 px à droite ; plein panneau sous 700 px.
  Trois actions Tauri : création, gestion des salons, permissions. Admissions
  et cartes utilisateurs/salons/serveur, style/palette Sion et traductions.
- Panneau conservé sous les dialogues. Création serveur publique/non chiffrée
  par défaut comme Tauri, avec choix type/visibilité/chiffrement et cible
  globale distincte d'une création dans l'espace courant.
- Listes de comptes/salons virtualisées, recherche locale, filtres par type,
  gestion d'un espace et confirmation de blocage d'un salon. MP connus et
  salon admin protégés. Actions de comptes avec confirmations/formulaires.
- Chargements comptes/statistiques/santé/salons séparés ; requêtes numérotées,
  annulation des lectures à la fermeture, filtrage des réponses périmées,
  actualisation du bon espace, arrêt à la perte des droits/déconnexion.
  Statistiques/santé actualisées toutes les 60 s uniquement tant que le panneau
  est ouvert. La présence connectée reste N/A dans le moteur Rust.
- Backend `admin.rs` : statuts des comptes limités à huit requêtes simultanées,
  arrêt de ces sondages si l'API manque, suppression de l'ancienne troncature
  silencieuse à 1 000 comptes. Promotion/rétrogradation sur les salons rejoints
  gérables, résultats partiels conservés ; gestion des salons via API existante.
  Les noms des salons inconnus non présents dans les métadonnées restent inconnus.
- Fixtures `parity-admin-*` : 1 512 comptes pour un nom contenant `large`,
  authentification fictive sauf `parity-admin-member`, MP connu ; mutations
  simulées et journalisées seulement dans le profil temporaire. Fichier de
  commandes `preview-admin-command.json` : hold/release/fail-accounts,
  late-error/revoke/scope. Aucun appel au serveur réel n'a été testé.

Dernière compilation réussie : `/tmp/sion-gpui-admin-build.log`, **1 min 18**.
Les sessions de compilation sont terminées. Aucun test graphique admin n'a
encore été exécuté pour ce nouveau lot et aucun nouveau commit admin créé.

## Reprendre ici

1. Relire le diff des fichiers admin et compiler si nécessaire avec
   `bash build-scripts/run-gpui.sh --build-only`. Le dev est dans
   `src-tauri/target/debug/sion-gpui` ; travailler depuis le lanceur, pas Cargo
   depuis la racine, pour préserver le cache et les réglages LiveKit.
2. Ajouter les bornes de contrôle manquantes aux boutons du module admin :
   le helper global `SionApp::button` ne fournit pas `record_bounds`. Les trois
   contrôles d'action et les champs en ont déjà ; filtres/confirmation/boutons
   de formulaire doivent être repérables pour les gestes isolés. Un helper
   local `admin_button` évitera de changer tous les boutons de l'application.
3. Écrire un parcours `check-gpui-admin.py` avec `Fixture` de
   `check-gpui-feedback.py`. Lancer via `run-gpui-headless.py`, Xvfb/Lavapipe
   privés, sous les mêmes limites. Vérifier panneau 280 px, trois actions,
   création et paramètres, permissions, fermeture d'un dialogue laissant le
   panneau ouvert, recherche/filtres, absence de suppression sur MP, annulation
   et confirmation, petite fenêtre, 1 512 comptes avec peu de lignes rendues,
   états d'erreur/attente, réponses périmées, changement d'espace et révocation.
   Examiner les captures ; notamment les badges des admissions et les tailles
   des formulaires. Les badges/hauteurs ont été rapprochés de Tauri mais pas vus.
4. Revoir l'ordre de `UiAction::Close` : `admin_close_level` a été inséré avant
   la gestion du plein écran vidéo ; Échap doit d'abord sortir du plein écran.
5. Exécuter `bash build-scripts/run-gpui.sh --test` (4 nouveaux tests purs écrits,
   pas encore exécutés : classement des salons/MP, admission inconnue, réponses
   du bot et parsing des listes serveur). Relancer le contrôle FR/EN et les
   régressions pertinentes : `check-gpui-remainder.py admin member` au minimum.
6. Mettre à jour `suivi-gpui.md` et `parite-gpui.md`, puis commiter uniquement
   nos fichiers GPUI. Pas de nouvelle release longue nécessaire pour valider
   ce lot en dev. Poursuivre ensuite brouillons/pièces jointes, collage/dépôt
   et import vidéo externe yt-dlp, puis les autres lignes de l'inventaire.

Les demandes d'autorisation répétées agacent l'utilisateur. Grouper les
validations et proposer des règles persistantes étroites pour les scripts Sion
si nécessaire ; respecter les contraintes de la session après relance.

## À préserver

Ne pas inclure dans nos commits les changements Tauri 2.0.3/Android présents
avant notre travail, `docs/gpui-memory-validation.md` (affirmations non vérifiées
d'un autre agent), le chmod de `check-gpui-atlas-stall.py`, ni les brouillons
`navigation.rs.fix`/`.temp`. La prod Tauri et le client actuellement ouvert
ne sont pas remplacés par les tests. La validation AMD nocturne réelle reste
ouverte après le défaut d'atlas corrigé, voir le rapport d'incident.
