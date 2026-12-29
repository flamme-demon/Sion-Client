/*
 * Offline preview of the page (reviews, test harness), never published on
 * join.sionchat.fr. Sample data, with the real package version at the date of
 * the preview.
 */
window.SION_JOIN_SAMPLE = {
  link: '#/%23accueil%3Asionchat.fr',
  summary: {
    room_id: '!Kq3xEXEMPLEaccueil:sionchat.fr',
    canonical_alias: '#accueil:sionchat.fr',
    name: 'Accueil',
    topic: "L'espace ouvert à tous : présente-toi, pose tes questions, trouve les salons de la communauté.",
    num_joined_members: 42,
    join_rule: 'public',
    room_type: 'm.space',
    encryption: null,
  },
  profile: { user_id: '@camille:sionchat.fr', displayname: 'Camille' },
  tokenValid: true,
  release: {
    version: '2.1.0-beta.4',
    prerelease: true,
    files: {
      windows: 'https://github.com/flamme-demon/Sion-Client/releases/download/v2.1.0-beta.4/Sion.Client_2.1.0-beta.4_x64-setup.exe',
      linux: 'https://github.com/flamme-demon/Sion-Client/releases/download/v2.1.0-beta.4/Sion_Client-2.1.0-beta.4-x86_64.AppImage',
      android: 'https://github.com/flamme-demon/Sion-Client/releases/download/v2.1.0-beta.4/Sion_Client-2.1.0-beta.4-arm64.apk',
    },
    page: 'https://github.com/flamme-demon/Sion-Client/releases/tag/v2.1.0-beta.4',
  },
};

addEventListener('DOMContentLoaded', () => {
  const views = [
    ['Invitation', '#/%23accueil%3Asionchat.fr'],
    ['Salon sans aperçu', '#/!inconnu%3Asionchat.fr/%24message?via=sionchat.fr'],
    ['Personne', '#/%40camille%3Asionchat.fr'],
    ['Accueil', ''],
    ['Lien invalide', '#/n-importe-quoi'],
    ['Créer un compte', 'inscription.html#serveur=sionchat.fr&jeton=EXEMPLE-MAQUETTE&expire=1830000000'],
    ['Invitation échue', 'inscription.html#serveur=sionchat.fr&jeton=EXEMPLE-MAQUETTE&expire=1700000000'],
  ];
  const bar = document.createElement('p');
  bar.className = 'sample';
  bar.append("Aperçu avec des données d'exemple :");
  for (const [label, hash] of views) {
    const button = document.createElement('button');
    button.type = 'button';
    button.textContent = label;
    // The invitation to create an account has its own page (/inscription).
    const page = /^inscription\.html#/.test(hash);
    const here = /\/inscription(?:\.html)?$/.test(location.pathname);
    button.addEventListener('click', () => {
      if (page || here) location.assign(page ? hash : `./${hash}`);
      else window.sionJoin.route(hash);
    });
    bar.append(button);
  }
  document.querySelector('main').before(bar);
});
