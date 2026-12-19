/* Page d'invitation de Sion (join.sionchat.fr).
 *
 * Sert aussi les invitations à créer un compte, sur sa propre adresse :
 * /inscription#serveur=…&jeton=…[&espace=…][&expire=…] (format de
 * src-tauri/sion-matrix/src/inscription.rs). Tout est après le « # » : le
 * token n'atteint jamais le serveur de la page. Ce chemin est le seul que
 * l'app Android ouvre directement (App Links, .well-known/assetlinks.json).
 *
 * Lit un lien au format de matrix.to : #/<adresse>[/<événement>]?via=…,
 * demande l'aperçu du salon à son serveur (room_summary, sans compte), puis
 * propose Sion et les autres applications Matrix. Les liens vers les autres
 * applications suivent ceux de matrix.to (github.com/matrix-org/matrix.to,
 * src/open/clients, Apache-2.0). Sion lit les mêmes adresses
 * (sion-gpui/src/backend/espaces.rs, adresse_espace). */
{
  const SITE = 'https://join.sionchat.fr/';
  const REPO = 'flamme-demon/Sion-Client';
  const RELEASES = `https://github.com/${REPO}/releases`;
  const DOWNLOADS = `${RELEASES}/download/`;
  // Sion 3.0, la première version qui ouvre ces liens, est encore en bêta :
  // la page propose la version la plus récente, bêta comprise.
  const WITH_PRERELEASES = true;
  const MAX_SERVERS = 8;
  const SAMPLE = window.SION_JOIN_SAMPLE || null;
  // inscription.html, copie de index.html servie sous /inscription.
  const SIGNUP_PAGE = /\/inscription(?:\.html)?$/.test(location.pathname);

  const STRINGS = {
    fr: {
      docTitle: 'Invitation Sion',
      homeTitle: "Les invitations Sion s'ouvrent ici",
      homeLead: "Un lien d'invitation mène à un salon, à un espace ou à une personne sur Matrix. Ouvre-le dans Sion, ou dans l'application Matrix de ton choix.",
      badLink: "Ce lien n'est pas une invitation : il faut l'adresse d'un salon, d'un espace ou d'une personne.",
      pasteLabel: "Lien d'invitation ou adresse",
      pastePlaceholder: 'https://matrix.to/#/#salon:serveur',
      pasteGo: 'Afficher',
      homeHow: "Dans Sion, « Copier le lien d'invitation » dans le menu d'un salon ou d'un espace donne un lien vers cette page.",
      sionTag: "Salons texte et vocaux, partage d'écran, chiffrement de bout en bout.",
      openSion: 'Ouvrir dans Sion',
      copyLink: 'Copier le lien',
      copyAddr: "Copier l'adresse",
      copied: 'Copié',
      openHint: "Rien ne s'est ouvert ? Installe Sion, lance-le une fois, puis rouvre ce lien.",
      userHint: 'Dans Sion, écris à cette personne avec « Écrire à un identifiant Matrix ».',
      kindRoom: 'Salon',
      kindSpace: 'Espace',
      kindUser: 'Personne',
      onServer: 'sur {server}',
      lookup: 'Recherche du salon…',
      lookupUser: 'Recherche du profil…',
      members1: '1 membre',
      membersN: '{n} membres',
      public: 'Ouvert à tous',
      knock: 'Sur demande',
      invite: 'Sur invitation',
      restricted: "Membres d'un espace",
      knock_restricted: "Sur demande ou membres d'un espace",
      encrypted: 'Chiffré',
      unnamed: 'Invitation Matrix',
      private: "Ce salon ne se dévoile qu'à ses membres. Le lien reste valable si tu peux le rejoindre.",
      missing: 'Le serveur ne trouve pas ce salon : le lien est peut-être périmé.',
      none: "Pas d'aperçu : le serveur du salon ne répond pas.",
      eventNote: 'Le lien mène à un message de ce salon.',
      noSion: 'Pas encore Sion ?',
      notOn: "Sion n'existe pas encore sur {os}.",
      dlFor: 'Télécharger pour {os}',
      dlGeneric: 'Télécharger Sion',
      version: 'Version {v}',
      beta: 'bêta',
      dlAll: 'Toutes les versions',
      othersTitle: 'Autres applications Matrix',
      othersLead: "Cette invitation est un lien Matrix : toute application compatible peut l'ouvrir.",
      open: 'Ouvrir',
      site: 'Site officiel',
      elsewhere: "Pour d'autres systèmes ({n})",
      allClients: 'Toutes les applications Matrix sur matrix.org',
      privacy: "Aucun suivi : ton navigateur demande l'aperçu directement au serveur du salon.",
      source: 'Code source',
      ios: 'iPhone et iPad',
      anyName: 'Autre application',
      anyDesc: "Le lien matrix: s'ouvre dans l'application Matrix choisie par ton système.",
      element: 'Le client Matrix le plus répandu.',
      schildi: 'Basé sur Element, avec des réglages en plus.',
      cinny: 'Simple et soigné, dans le navigateur ou sur ordinateur.',
      fluffy: 'Messagerie simple et colorée, pensée pour le mobile.',
      nheko: 'Application de bureau native.',
      fractal: "L'application Matrix de GNOME.",
      neochat: "L'application Matrix de KDE.",
      signupDoc: 'Invitation à créer un compte · Sion',
      signupTitle: 'Une invitation pour créer ton compte',
      signupTag: 'Crée ton compte sur {server} avec cette invitation.',
      signupOpen: "Ouvrir l'invitation dans Sion",
      signupOnce: 'Pour un seul compte',
      signupUntil: "Valable jusqu'au {date}",
      signupChecking: "Vérification de l'invitation…",
      signupValid: 'Invitation valable',
      signupSpent: 'Ne vaut plus',
      signupSpentNote: 'Cette invitation a déjà servi, a expiré ou a été révoquée. Demande un nouveau lien à un admin de {server}.',
      signupHint: "Rien ne s'est ouvert ? Installe Sion, lance-le une fois, puis rouvre ce lien. Sion peut aussi scanner le QR code de l'invitation.",
      stepsTitle: 'Comment ça se passe',
      step1: 'Installe Sion sur ton téléphone ou ton ordinateur.',
      step2: "Ouvre l'invitation dans Sion : le serveur et le token sont déjà remplis.",
      step3: 'Choisis ton nom et ton mot de passe. Un admin du serveur valide ensuite ton compte.',
      otherTitle: 'Avec une autre application Matrix',
      otherLead: "Toute application qui gère les tokens d'inscription peut créer le compte avec ces deux informations.",
      serverLabel: 'Serveur',
      tokenLabel: "Token d'invitation",
      copy: 'Copier',
      privacySignup: "Aucun suivi : ton navigateur demande seulement au serveur de l'invitation si elle vaut encore.",
      badSignup: "Ce lien d'invitation est incomplet ou abîmé. Demande-le à nouveau à la personne qui te l'a envoyé.",
    },
    en: {
      docTitle: 'Sion invitation',
      homeTitle: 'Sion invitations open here',
      homeLead: 'An invitation link leads to a room, a space or a person on Matrix. Open it in Sion, or in the Matrix app you prefer.',
      badLink: "This isn't an invitation link: it needs the address of a room, a space or a person.",
      pasteLabel: 'Invitation link or address',
      pastePlaceholder: 'https://matrix.to/#/#room:server',
      pasteGo: 'Show',
      homeHow: 'In Sion, “Copy the invitation link” in a room or space menu gives a link to this page.',
      sionTag: 'Text and voice rooms, screen sharing, end-to-end encryption.',
      openSion: 'Open in Sion',
      copyLink: 'Copy link',
      copyAddr: 'Copy address',
      copied: 'Copied',
      openHint: 'Nothing opened? Install Sion, launch it once, then open this link again.',
      userHint: 'In Sion, write to this person with “Message a Matrix ID”.',
      kindRoom: 'Room',
      kindSpace: 'Space',
      kindUser: 'Person',
      onServer: 'on {server}',
      lookup: 'Looking up the room…',
      lookupUser: 'Looking up the profile…',
      members1: '1 member',
      membersN: '{n} members',
      public: 'Open to everyone',
      knock: 'Ask to join',
      invite: 'Invite only',
      restricted: 'Members of a space',
      knock_restricted: 'Ask to join, or members of a space',
      encrypted: 'Encrypted',
      unnamed: 'Matrix invitation',
      private: 'This room only reveals itself to its members. The link still works if you can join it.',
      missing: "The server can't find this room: the link may be out of date.",
      none: "No preview: the room's server isn't responding.",
      eventNote: 'The link points to a message in this room.',
      noSion: "Don't have Sion yet?",
      notOn: "Sion isn't available on {os} yet.",
      dlFor: 'Download for {os}',
      dlGeneric: 'Download Sion',
      version: 'Version {v}',
      beta: 'beta',
      dlAll: 'All versions',
      othersTitle: 'Other Matrix apps',
      othersLead: 'This invitation is a Matrix link: any compatible app can open it.',
      open: 'Open',
      site: 'Official website',
      elsewhere: 'For other systems ({n})',
      allClients: 'All Matrix apps on matrix.org',
      privacy: "No tracking: your browser asks the room's server for the preview directly.",
      source: 'Source code',
      ios: 'iPhone and iPad',
      anyName: 'Another app',
      anyDesc: "The matrix: link opens in your system's Matrix app.",
      element: 'The most widely used Matrix client.',
      schildi: 'Based on Element, with extra settings.',
      cinny: 'Simple and polished, in the browser or on desktop.',
      fluffy: 'A simple, colourful messenger built for mobile.',
      nheko: 'A native desktop app.',
      fractal: 'The GNOME Matrix app.',
      neochat: 'The KDE Matrix app.',
      signupDoc: 'Invitation to create an account · Sion',
      signupTitle: 'An invitation to create your account',
      signupTag: 'Create your account on {server} with this invitation.',
      signupOpen: 'Open the invitation in Sion',
      signupOnce: 'For a single account',
      signupUntil: 'Valid until {date}',
      signupChecking: 'Checking the invitation…',
      signupValid: 'Valid invitation',
      signupSpent: 'No longer valid',
      signupSpentNote: 'This invitation has already been used, has expired or was revoked. Ask an admin of {server} for a new link.',
      signupHint: "Nothing opened? Install Sion, launch it once, then open this link again. Sion can also scan the invitation's QR code.",
      stepsTitle: 'How it works',
      step1: 'Install Sion on your phone or computer.',
      step2: 'Open the invitation in Sion: the server and the token are already filled in.',
      step3: 'Choose your name and password. A server admin then approves your account.',
      otherTitle: 'With another Matrix app',
      otherLead: 'Any app that supports registration tokens can create the account with these two details.',
      serverLabel: 'Server',
      tokenLabel: 'Invitation token',
      copy: 'Copy',
      privacySignup: "No tracking: your browser only asks the invitation's server whether it is still valid.",
      badSignup: 'This invitation link is incomplete or damaged. Ask the person who sent it for it again.',
    },
  };

  const storage = {
    get(key) { try { return localStorage.getItem(key); } catch { return null; } },
    set(key, value) { try { localStorage.setItem(key, value); } catch { /* navigation privée */ } },
  };
  const preferred = storage.get('sion-join-lang');
  let lang = preferred === 'fr' || preferred === 'en' ? preferred
    : ((navigator.languages || [navigator.language || '']).find((l) => /^(fr|en)\b/i.test(l)) || 'en').slice(0, 2).toLowerCase();
  const t = (key, vars = {}) => (STRINGS[lang][key] ?? key).replace(/\{(\w+)\}/g, (_, k) => vars[k] ?? '');

  const ua = navigator.userAgent;
  const platform = /android/i.test(ua) ? 'android'
    : /iphone|ipad|ipod/i.test(ua) || (/macintosh/i.test(ua) && navigator.maxTouchPoints > 1) ? 'ios'
    : /windows/i.test(ua) ? 'windows'
    : /mac os x|macintosh/i.test(ua) ? 'mac'
    : /linux|x11|cros/i.test(ua) ? 'linux' : 'other';
  const mobile = platform === 'android' || platform === 'ios';
  const OS_NAMES = { web: 'Web', windows: 'Windows', mac: 'macOS', linux: 'Linux', android: 'Android', ios: 'iOS' };
  const PACKAGES = { windows: 'Windows', linux: 'Linux (AppImage)', android: 'Android (APK)' };

  const $ = (id) => document.getElementById(id);
  function h(tag, props, ...kids) {
    const el = document.createElement(tag);
    for (const [k, v] of Object.entries(props || {})) {
      if (v == null || v === false) continue;
      if (k === 'class') el.className = v;
      else if (k.startsWith('on')) el.addEventListener(k.slice(2), v);
      else el.setAttribute(k, v === true ? '' : v);
    }
    for (const kid of kids.flat()) if (kid != null && kid !== false) el.append(kid);
    return el;
  }

  /* ---- Adresses ---- */

  const SERVER = /^(?:[a-z0-9](?:[a-z0-9-]*[a-z0-9])?\.)*[a-z0-9](?:[a-z0-9-]*[a-z0-9])?(?::\d{1,5})?$|^\[[0-9a-f:.]+\](?::\d{1,5})?$/i;
  const decode = (s) => { try { return decodeURIComponent(s); } catch { return null; } };
  const serverOf = (id) => { const i = id.indexOf(':'); return i === -1 ? null : id.slice(i + 1); };

  function valid(id) {
    if (typeof id !== 'string' || id.length < 2 || id.length > 255 || /[\s/]/.test(id)) return false;
    const server = serverOf(id);
    if (id[0] === '#' || id[0] === '@') return server !== null && id.indexOf(':') > 1 && SERVER.test(server);
    // Salons v12 : identifiant sans serveur.
    if (id[0] === '!') return server === null || (id.indexOf(':') > 1 && SERVER.test(server));
    return false;
  }

  function makeTarget(id, event, via) {
    if (!valid(id)) return 'bad';
    if (event != null && (id[0] === '@' || !/^\$[^\s/]{1,254}$/.test(event))) return 'bad';
    const servers = [];
    for (const s of [serverOf(id), ...via]) if (s && SERVER.test(s) && !servers.includes(s)) servers.push(s);
    return { id, event: event || null, servers: servers.slice(0, MAX_SERVERS) };
  }

  // Invitation à créer un compte : mêmes règles que lire_invitation
  // (sion-matrix/src/inscription.rs).
  const TOKEN = /^[A-Za-z0-9._~-]{1,64}$/;
  function signupFrom(query) {
    const fields = {};
    for (const pair of query.split('&')) {
      if (!pair) continue;
      const i = pair.indexOf('=');
      if (i === -1) return 'bad';
      const key = pair.slice(0, i);
      const raw = pair.slice(i + 1);
      // Recopié depuis la barre d'adresse, un lien arrive souvent décodé
      // (« ! » au lieu de « %21 ») : seuls les champs décodés sont vérifiés.
      if (!['serveur', 'jeton', 'espace', 'expire'].includes(key) || key in fields || /\s/.test(raw)) return 'bad';
      const value = decode(raw);
      if (value === null) return 'bad';
      fields[key] = value;
    }
    const { serveur, jeton, espace, expire } = fields;
    if (!serveur || !SERVER.test(serveur) || !jeton || !TOKEN.test(jeton)) return 'bad';
    // valid() : un alias a toujours son serveur, un ID v12 n'en a plus.
    if (espace !== undefined && !(/^[!#]/.test(espace) && valid(espace))) return 'bad';
    if (expire !== undefined && !/^\d{1,12}$/.test(expire)) return 'bad';
    return { signup: true, server: serveur.toLowerCase(), token: jeton, space: espace || null, expire: expire === undefined ? null : Number(expire) };
  }

  const signupLink = (invite) => `${SITE}inscription#${signupQuery(invite)}`;

  function signupQuery(invite) {
    const enc = (v) => encodeURIComponent(v).replace(/[!'()*]/g, (c) => `%${c.charCodeAt(0).toString(16).toUpperCase()}`);
    let q = `serveur=${enc(invite.server)}&jeton=${enc(invite.token)}`;
    if (invite.space) q += `&espace=${enc(invite.space)}`;
    if (invite.expire != null) q += `&expire=${invite.expire}`;
    return q;
  }

  // #/<adresse>[/<événement>]?via=a&via=b (matrix.to, join.sionchat.fr).
  function fromFragment(hash) {
    if (SIGNUP_PAGE) return signupFrom(hash.replace(/^#/, ''));
    const rest = hash.replace(/^#\/?/, '');
    if (!rest) return null;
    const q = rest.indexOf('?');
    const path = q === -1 ? rest : rest.slice(0, q);
    const via = new URLSearchParams(q === -1 ? '' : rest.slice(q + 1)).getAll('via');
    const [first, ...others] = path.split('/');
    const id = decode(first);
    const event = others.length ? decode(others.join('/')) : null;
    if (id === null || (others.length && event === null)) return 'bad';
    return makeTarget(id, event, via);
  }

  function fromText(text) {
    const s = text.trim();
    if (!s) return null;
    const signup = s.startsWith(SITE) && /^inscription\/?#(.*)$/i.exec(s.slice(SITE.length));
    if (signup) return signupFrom(signup[1]);
    for (const page of ['https://matrix.to/', 'https://www.matrix.to/', SITE]) {
      if (s.startsWith(page)) {
        const i = s.indexOf('#');
        return i === -1 ? 'bad' : fromFragment(s.slice(i));
      }
    }
    const invitation = /^sion:(?:\/\/)?inscription\?([^#]*)$/i.exec(s);
    if (invitation) return signupFrom(invitation[1]);
    const m = /^(?:matrix|sion):(r|roomid|u)\/([^/?#]+)(?:\/e\/([^/?#]+))?(?:\?([^#]*))?$/.exec(s);
    if (m) {
      const id = decode(m[2]);
      const event = m[3] ? decode(m[3]) : null;
      if (id === null || (m[3] && event === null)) return 'bad';
      const sigil = { r: '#', roomid: '!', u: '@' }[m[1]];
      return makeTarget(sigil + id, event === null ? null : `$${event}`, new URLSearchParams(m[4] || '').getAll('via'));
    }
    return /^[#!@]/.test(s) ? makeTarget(s, null, []) : 'bad';
  }

  const viaQuery = (target, sep = '&') => target.servers.map((s) => `via=${encodeURIComponent(s)}`).join(sep);

  function fragment(target) {
    let f = `#/${encodeURIComponent(target.id)}`;
    if (target.event) f += `/${encodeURIComponent(target.event)}`;
    const via = target.servers.filter((s) => s !== serverOf(target.id));
    return via.length ? `${f}?${via.map((s) => `via=${encodeURIComponent(s)}`).join('&')}` : f;
  }

  // matrix:roomid/…?action=join&via=… (MSC2312) ; « sion: » suit le même format.
  function uri(scheme, target) {
    const bare = (s) => encodeURIComponent(s.slice(1));
    if (target.id[0] === '@') return `${scheme}:u/${bare(target.id)}?action=chat`;
    let u = `${scheme}:${target.id[0] === '#' ? 'r' : 'roomid'}/${bare(target.id)}`;
    if (target.event) u += `/e/${bare(target.event)}`;
    return `${u}?action=join${target.servers.map((s) => `&via=${encodeURIComponent(s)}`).join('')}`;
  }

  /* ---- Autres applications (formats de matrix.to) ---- */

  function elementLike(host, target) {
    if (target.id[0] === '@') return `${host}/#/user/${encodeURIComponent(target.id)}`;
    let link = `${host}/#/room/${encodeURIComponent(target.id)}`;
    if (target.event) link += `/${encodeURIComponent(target.event)}`;
    return target.servers.length ? `${link}?${viaQuery(target)}` : link;
  }
  function cinny(target) {
    if (target.id[0] === '@') return `https://app.cinny.in/direct/create?userId=${encodeURIComponent(target.id)}`;
    let link = `https://app.cinny.in/home/${encodeURIComponent(target.id)}`;
    if (target.event) link += `/${encodeURIComponent(target.event)}`;
    return target.servers.length ? `${link}?via=${target.servers.map((s) => encodeURIComponent(s)).join(',')}` : link;
  }
  const CLIENTS = [
    { key: 'element', name: 'Element', on: ['web', 'windows', 'mac', 'linux', 'android', 'ios'], site: 'https://element.io/download', open: (x) => elementLike('https://app.element.io', x) },
    { key: 'schildi', name: 'SchildiChat', on: ['web', 'windows', 'mac', 'linux', 'android'], site: 'https://schildi.chat', open: (x) => elementLike('https://app.schildi.chat', x) },
    { key: 'cinny', name: 'Cinny', on: ['web', 'windows', 'mac', 'linux'], site: 'https://cinny.in', open: cinny },
    { key: 'fluffy', name: 'FluffyChat', on: ['web', 'windows', 'mac', 'linux', 'android', 'ios'], site: 'https://fluffychat.im', open: (x) => (mobile ? `im.fluffychat://chat/${x.id}` : null) },
    { key: 'nheko', name: 'Nheko', on: ['windows', 'mac', 'linux'], site: 'https://github.com/Nheko-Reborn/nheko', open: (x) => (platform === 'linux' || platform === 'windows' ? uri('matrix', x) : null) },
    { key: 'fractal', name: 'Fractal', on: ['linux'], site: 'https://flathub.org/apps/org.gnome.Fractal', open: (x) => (platform === 'linux' ? uri('matrix', x) : null) },
    { key: 'neochat', name: 'NeoChat', on: ['linux'], site: 'https://apps.kde.org/neochat/', open: (x) => (platform === 'linux' ? uri('matrix', x) : null) },
  ];
  const usable = (client) => client.on.includes(platform) || (client.on.includes('web') && !mobile);

  /* ---- Réseau ---- */

  function get(url, ms = 6000) {
    const abort = new AbortController();
    const timer = setTimeout(() => abort.abort(), ms);
    return fetch(url, { signal: abort.signal, credentials: 'omit', referrerPolicy: 'no-referrer' })
      .then((r) => {
        if (r.ok) return r.json();
        throw Object.assign(new Error(`HTTP ${r.status}`), { status: r.status });
      })
      .finally(() => clearTimeout(timer));
  }

  async function homeserver(server) {
    try {
      const wk = await get(`https://${server}/.well-known/matrix/client`, 4000);
      const base = wk && wk['m.homeserver'] && wk['m.homeserver'].base_url;
      if (typeof base === 'string' && /^https:\/\/[^\s/?#]+(\/[^\s?#]*)?$/.test(base)) return base.replace(/\/+$/, '');
    } catch { /* pas de .well-known : le serveur répond lui-même */ }
    return `https://${server}`;
  }

  function summary(target) {
    if (SAMPLE) {
      const s = SAMPLE.summary;
      return s && (target.id === s.room_id || target.id === s.canonical_alias) ? Promise.resolve(s)
        : Promise.reject(Object.assign(new Error('aperçu'), { status: 403 }));
    }
    return Promise.any(target.servers.slice(0, 3).map(async (server) => {
      const base = await homeserver(server);
      const via = viaQuery(target);
      const j = await get(`${base}/_matrix/client/v1/room_summary/${encodeURIComponent(target.id)}${via ? `?${via}` : ''}`);
      if (!j || typeof j.room_id !== 'string') throw new Error('aperçu');
      return j;
    }));
  }

  async function profile(target) {
    if (SAMPLE) return SAMPLE.profile && SAMPLE.profile.user_id === target.id ? SAMPLE.profile : Promise.reject(new Error('profil'));
    const base = await homeserver(serverOf(target.id));
    return get(`${base}/_matrix/client/v3/profile/${encodeURIComponent(target.id)}`);
  }

  // Le token vaut-il encore ? Seul le serveur de l'invitation est interrogé.
  async function tokenValid(invite) {
    if (SAMPLE) return SAMPLE.tokenValid !== false;
    const base = await homeserver(invite.server);
    const j = await get(`${base}/_matrix/client/v1/register/m.login.registration_token/validity?token=${encodeURIComponent(invite.token)}`);
    if (!j || typeof j.valid !== 'boolean') throw new Error('validité');
    return j.valid;
  }

  async function latestRelease() {
    if (SAMPLE) return SAMPLE.release || null;
    const list = await get(`https://api.github.com/repos/${REPO}/releases?per_page=10`, 8000);
    for (const rel of Array.isArray(list) ? list : []) {
      if (!rel || rel.draft || (rel.prerelease && !WITH_PRERELEASES)) continue;
      const files = {};
      for (const a of rel.assets || []) {
        const url = a && a.browser_download_url;
        const name = a && a.name;
        if (typeof url !== 'string' || typeof name !== 'string' || !url.startsWith(DOWNLOADS)) continue;
        if (/_x64-setup\.exe$/.test(name)) files.windows = url;
        else if (/-x86_64\.AppImage$/.test(name)) files.linux = url;
        else if (/\.apk$/.test(name)) files.android = url;
      }
      if (!files.windows && !files.linux) continue;
      const page = typeof rel.html_url === 'string' && rel.html_url.startsWith(`${RELEASES}/`) ? rel.html_url : RELEASES;
      return { version: String(rel.tag_name || '').replace(/^v/, ''), prerelease: !!rel.prerelease, files, page };
    }
    return null;
  }

  /* ---- État et rendu ---- */

  const state = { view: 'home', bad: false, target: null, info: null, fresh: false, release: null, opened: false };
  let ticket = 0;
  let shown;

  function hue(text) {
    let n = 0;
    for (const c of text) n = (n * 31 + c.codePointAt(0)) % 360;
    return n;
  }
  const initial = (text) => ([...text.replace(/^[#!@]/, '')].find((c) => /[\p{L}\p{N}]/u.test(c)) || '#').toUpperCase();
  const plural = (n) => (n === 1 ? t('members1') : t('membersN', { n: n.toLocaleString(lang) }));

  async function copy(text, button, label) {
    let ok = false;
    try { await navigator.clipboard.writeText(text); ok = true; } catch {
      const area = h('textarea', { readonly: true });
      area.value = text;
      area.style.position = 'fixed';
      area.style.opacity = '0';
      document.body.append(area);
      area.select();
      try { ok = document.execCommand('copy'); } catch { ok = false; }
      area.remove();
    }
    if (!ok) return;
    clearTimeout(button.copyTimer);
    if (label) button.textContent = t('copied');
    button.classList.add('done');
    button.setAttribute('aria-label', t('copied'));
    button.copyTimer = setTimeout(() => {
      button.classList.remove('done');
      if (label) button.textContent = t(label);
      button.setAttribute('aria-label', t(button.dataset.tLabel || label));
    }, 1600);
  }

  function renderGet(box) {
    const r = state.release;
    const mine = r && r.files[platform];
    const absent = platform === 'mac' || platform === 'ios';
    const others = h('span', { class: 'others' });
    if (r) {
      others.append(h('span', null, t('version', { v: r.version }) + (r.prerelease ? ` · ${t('beta')}` : '')));
      for (const os of ['windows', 'linux', 'android']) {
        if (os !== platform && r.files[os]) others.append(h('a', { href: r.files[os] }, PACKAGES[os]));
      }
    }
    others.append(h('a', { href: RELEASES, rel: 'noopener' }, t('dlAll')));
    box.replaceChildren(
      h('span', null, absent ? t('notOn', { os: platform === 'ios' ? t('ios') : 'macOS' }) : t('noSion')),
      mine ? h('a', { class: 'btn tonal', href: mine }, t('dlFor', { os: PACKAGES[platform] }))
        : absent ? null : h('a', { class: 'btn tonal', href: r ? r.page : RELEASES, rel: 'noopener' }, t('dlGeneric')),
      others,
    );
    box.classList.toggle('lit', state.opened);
  }

  function clientRow(client, target, here) {
    const link = here ? client.open(target) : null;
    const action = !here ? null
      : link ? h('a', { class: 'btn sm', href: link, rel: 'noopener' }, t('open'))
      : h('button', { type: 'button', class: 'btn sm', 'data-t-label': 'copyAddr', onclick: (e) => copy(target.id, e.currentTarget, 'copyAddr') }, t('copyAddr'));
    const mono = h('span', { class: 'mono', 'aria-hidden': 'true' }, client.name[0]);
    const name = h('a', { class: 'site', href: client.site, rel: 'noopener', title: t('site') }, client.name, h('span', { 'aria-hidden': 'true' }, ' ↗'));
    // Les systèmes ne sont rappelés que là où l'application manque.
    const where = here ? null : h('span', { class: 'where' }, client.on.map((os) => OS_NAMES[os]).join(' · '));
    return h('li', null, mono,
      h('div', null, h('strong', null, name), h('span', { class: 'desc' }, t(client.key)), where),
      h('div', { class: 'go' }, action));
  }

  function renderInvite() {
    const { target, info } = state;
    const user = target.id[0] === '@';
    const data = info && typeof info === 'object' ? info : null;
    // Sans aperçu : l'alias ou la personne sans serveur, jamais un identifiant
    // opaque en titre.
    const fallback = target.id[0] === '!' ? t('unnamed') : target.id.slice(0, target.id.indexOf(':'));
    const name = (user ? data && data.displayname : data && (data.name || data.canonical_alias)) || fallback;
    const address = !user && data && data.canonical_alias && target.id[0] === '!' ? data.canonical_alias : target.id;
    const server = serverOf(address) || serverOf(target.id) || target.servers[0];

    const mono = $('mono');
    mono.textContent = data || target.id[0] !== '!' ? initial(name) : '#';
    mono.style.setProperty('--h', hue(target.id));
    $('name').textContent = name;
    $('addr').textContent = address;
    document.title = `${name} · Sion`;

    const facts = [];
    const kind = user ? t('kindUser') : data && data.room_type === 'm.space' ? t('kindSpace') : t('kindRoom');
    if (user || data) facts.push(h('li', { class: 'kind' }, kind));
    if (data && !user) {
      if (Number.isFinite(data.num_joined_members)) facts.push(h('li', null, plural(data.num_joined_members)));
      if (STRINGS.fr[data.join_rule] && ['public', 'knock', 'invite', 'restricted', 'knock_restricted'].includes(data.join_rule)) facts.push(h('li', null, t(data.join_rule)));
      if (data.encryption || data['im.nheko.summary.encryption']) facts.push(h('li', null, t('encrypted')));
    }
    if (server) facts.push(h('li', null, t('onServer', { server })));
    if (info === 'wait') facts.push(h('li', { class: 'wait' }, t(user ? 'lookupUser' : 'lookup')));
    $('facts').replaceChildren(...facts);

    const topic = !user && data && typeof data.topic === 'string' ? data.topic.trim().slice(0, 600) : '';
    $('topic').textContent = topic;
    $('topic').hidden = !topic;
    const note = !user && ['private', 'missing', 'none'].includes(info) ? t(info) : target.event ? t('eventNote') : '';
    $('note').textContent = note;
    $('note').hidden = !note;
    for (const id of ['facts', 'topic', 'note']) $(id).classList.toggle('fade', state.fresh);
    state.fresh = false;

    const open = $('open-sion');
    open.hidden = user || platform === 'mac' || platform === 'ios';
    open.href = user ? '#' : uri('sion', target);
    $('user-hint').hidden = !user;
    $('open-hint').hidden = !state.opened;
    $('open-hint').classList.toggle('lit', state.opened);

    const here = CLIENTS.filter(usable);
    const away = CLIENTS.filter((c) => !usable(c));
    const any = h('li', null, h('span', { class: 'mono', 'aria-hidden': 'true' }, 'M'),
      h('div', null, h('strong', null, t('anyName')), h('span', { class: 'desc' }, t('anyDesc'))),
      h('div', { class: 'go' }, h('a', { class: 'btn sm', href: uri('matrix', target) }, t('open'))));
    $('clients').replaceChildren(...here.map((c) => clientRow(c, target, true)), any);
    $('clients-elsewhere').replaceChildren(...away.map((c) => clientRow(c, target, false)));
    $('elsewhere').hidden = !away.length;
    $('elsewhere-title').textContent = t('elsewhere', { n: away.length });
  }

  function renderSignup() {
    const invite = state.target;
    const now = Date.now() / 1000;
    const expired = invite.expire != null && invite.expire <= now;
    const spent = expired || state.info === false;
    $('signup-mono').textContent = initial(invite.server);
    $('signup-mono').style.setProperty('--h', hue(invite.server));
    $('signup-server').textContent = invite.server;
    $('signup-tag').textContent = t('signupTag', { server: invite.server });
    document.title = t('signupDoc');

    const facts = [h('li', { class: 'kind' }, t('signupOnce'))];
    if (invite.expire != null && !expired) {
      const date = new Date(invite.expire * 1000).toLocaleDateString(lang, { day: 'numeric', month: 'long' });
      facts.push(h('li', null, t('signupUntil', { date })));
    }
    if (spent) facts.push(h('li', { class: 'bad' }, t('signupSpent')));
    else if (state.info === 'wait') facts.push(h('li', { class: 'wait' }, t('signupChecking')));
    else if (state.info === true) facts.push(h('li', { class: 'ok' }, t('signupValid')));
    $('signup-facts').replaceChildren(...facts);
    $('signup-note').textContent = spent ? t('signupSpentNote', { server: invite.server }) : '';
    $('signup-note').hidden = !spent;
    for (const id of ['signup-facts', 'signup-note']) $(id).classList.toggle('fade', state.fresh);
    state.fresh = false;

    const open = $('signup-open');
    open.hidden = spent || platform === 'mac' || platform === 'ios';
    open.href = `sion:inscription?${signupQuery(invite)}`;
    $('signup-copy').hidden = spent;
    $('signup-hint').hidden = !state.opened;
    $('signup-hint').classList.toggle('lit', state.opened);
    $('signup-server-value').textContent = invite.server;
    $('signup-token').textContent = invite.token;
    $('signup-manual').hidden = spent;
  }

  function render() {
    document.documentElement.lang = lang;
    for (const el of document.querySelectorAll('[data-t]')) el.textContent = t(el.dataset.t);
    for (const el of document.querySelectorAll('[data-t-label]')) {
      el.setAttribute('aria-label', t(el.dataset.tLabel));
      el.title = t(el.dataset.tLabel);
    }
    for (const b of document.querySelectorAll('[data-lang]')) b.setAttribute('aria-pressed', String(b.dataset.lang === lang));
    $('paste-input').placeholder = t('pastePlaceholder');
    $('home').hidden = state.view !== 'home';
    $('invite').hidden = state.view !== 'invite';
    $('signup').hidden = state.view !== 'signup';
    $('home-error').hidden = !state.bad;
    $('home-error').textContent = t(SIGNUP_PAGE ? 'badSignup' : 'badLink');
    $('privacy').textContent = t(state.view === 'signup' ? 'privacySignup' : 'privacy');
    if (state.view === 'invite') renderInvite();
    else if (state.view === 'signup') renderSignup();
    else document.title = t('docTitle');
    for (const box of document.querySelectorAll('[data-get]')) renderGet(box);
  }

  function route(hash) {
    if (hash === shown) return;
    shown = hash;
    const target = fromFragment(hash || '');
    const mine = ++ticket;
    state.opened = false;
    if (target === null || target === 'bad') {
      Object.assign(state, { view: 'home', bad: target === 'bad', target: null, info: null });
      render();
      return;
    }
    if (target.signup) {
      const expired = target.expire != null && target.expire <= Date.now() / 1000;
      Object.assign(state, { view: 'signup', bad: false, target, info: expired ? null : 'wait' });
      render();
      if (expired) return;
      // Pas de réponse lisible : rien n'est affirmé, Sion vérifiera.
      tokenValid(target).then((valid) => valid, () => null).then((valid) => {
        if (mine !== ticket) return;
        state.info = valid;
        state.fresh = true;
        render();
      });
      return;
    }
    Object.assign(state, { view: 'invite', bad: false, target, info: 'wait' });
    render();
    const lookup = target.id[0] === '@' ? profile(target) : summary(target);
    // 403 : salon réservé à ses membres (accès « restricted » ou sur
    // invitation) ; 404 partout : inconnu ; le reste : serveur muet.
    const failed = (error) => {
      const errors = (error && error.errors) || [error];
      if (errors.some((e) => e && e.status === 403)) return 'private';
      return errors.every((e) => e && e.status === 404) ? 'missing' : 'none';
    };
    lookup.then((info) => info, failed).then((info) => {
      if (mine !== ticket) return;
      state.info = info && typeof info === 'object' ? info : typeof info === 'string' ? info : 'none';
      state.fresh = true;
      render();
    });
  }

  /* ---- Événements ---- */

  let openTimer;
  const watchOpen = () => {
    let left = false;
    const away = () => { left = true; };
    window.addEventListener('blur', away, { once: true });
    document.addEventListener('visibilitychange', away, { once: true });
    clearTimeout(openTimer);
    openTimer = setTimeout(() => {
      window.removeEventListener('blur', away);
      document.removeEventListener('visibilitychange', away);
      if (left || (state.view !== 'invite' && state.view !== 'signup')) return;
      state.opened = true;
      render();
    }, 1800);
  };
  $('open-sion').addEventListener('click', watchOpen);
  $('signup-open').addEventListener('click', watchOpen);
  $('signup-copy').addEventListener('click', (e) => {
    if (state.target && state.target.signup) copy(signupLink(state.target), e.currentTarget, 'copyLink');
  });
  $('signup-copy-server').addEventListener('click', (e) => {
    if (state.target && state.target.signup) copy(state.target.server, e.currentTarget, 'copy');
  });
  $('signup-copy-token').addEventListener('click', (e) => {
    if (state.target && state.target.signup) copy(state.target.token, e.currentTarget, 'copy');
  });
  $('copy-link').addEventListener('click', (e) => {
    if (state.target) copy(SITE + fragment(state.target), e.currentTarget, 'copyLink');
  });
  $('copy-addr').addEventListener('click', (e) => {
    if (state.target) copy($('addr').textContent, e.currentTarget);
  });
  $('paste').addEventListener('submit', (e) => {
    e.preventDefault();
    const target = fromText($('paste-input').value);
    if (!target || target === 'bad') {
      state.bad = true;
      render();
      return;
    }
    if (target.signup || SIGNUP_PAGE) {
      // Chaque sorte de lien a sa page : on y va.
      location.assign(target.signup ? signupLink(target) : `${SIGNUP_PAGE ? './' : ''}${fragment(target)}`);
      return;
    }
    const hash = fragment(target);
    try { history.pushState(null, '', hash); } catch { /* cadre isolé */ }
    route(hash);
  });
  for (const b of document.querySelectorAll('[data-lang]')) {
    b.addEventListener('click', () => {
      lang = b.dataset.lang;
      storage.set('sion-join-lang', lang);
      render();
    });
  }
  window.addEventListener('hashchange', () => route(location.hash));

  latestRelease().then((release) => { state.release = release; render(); }, () => {});
  route(location.hash || (SAMPLE ? SAMPLE.link : ''));
  window.sionJoin = { route: (hash) => { shown = undefined; route(hash); } };
}
