// The schedule page. The server checks every rule again: this code only shows and asks.
'use strict';

const TEXT = {
  fr: {
    locale: 'fr-CA',
    title: 'Mon horaire',
    onNow: (end) => `Vous répondez jusqu’à ${end}`,
    next: (day, range) => `Prochaine plage : ${day}, ${range}`,
    none: 'Aucune heure à venir',
    noneHint: 'Touchez un jour pour vous ajouter.',
    otherOnNow: (end) => `Répond jusqu’à ${end}`,
    otherNoneHint: 'Touchez un jour pour ajouter des heures.',
    someoneElse: (name) => `Vous modifiez l’horaire de ${name}`,
    line: 'Ligne',
    weekOf: (day) => `Semaine du ${day}`,
    more: 'Voir 4 semaines de plus',
    addHours: 'Ajouter des heures',
    addOn: (day) => `Ajouter des heures le ${day}`,
    newShift: 'Ajouter des heures',
    editShift: 'Modifier la plage',
    date: 'Date',
    from: 'De',
    to: 'À',
    nextDay: 'Se termine le lendemain.',
    weekly: 'Répéter chaque semaine',
    until: 'Jusqu’au (vide = sans fin)',
    repeats: 'se répète',
    nextMorning: 'jusqu’au lendemain',
    scopeOne: 'Cette date seulement',
    scopeFollowing: 'Cette date et les suivantes',
    notWeekly: 'Cette série ne se répète pas une fois par semaine : les heures se changent une date à la fois. Vous pouvez toujours la retirer à partir de cette date.',
    skipped: 'Les dates déjà retirées de cette série reviendront.',
    save: 'Enregistrer',
    saving: 'Enregistrement…',
    remove: 'Retirer',
    keep: 'Ne rien changer',
    close: 'Fermer',
    saved: 'Enregistré. L’acheminement des messages suivra d’ici 10 minutes.',
    removed: 'Retiré. L’acheminement des messages suivra d’ici 10 minutes.',
    uncovered: (periods) => `Personne ne répondrait :\n${periods}`,
    saveAnyway: 'Enregistrer quand même',
    removeAnyway: 'Retirer quand même',
    overlap: (periods) => `Vous avez déjà des heures à ce moment :\n${periods}`,
    pickBlock: 'Choisissez une plage.',
    noBlock: 'Aucune plage ce jour-là. Choisissez une autre date.',
    fill: 'Indiquez la date, le début et la fin.',
    adminTitle: 'Réglages (administrateur)',
    notAdmitted: 'Cette personne ne fait pas partie des répondants de cette ligne.',
    admit: 'Admettre comme répondant',
    admitted: 'Admis parmi les répondants.',
    removePerson: 'Retirer des répondants',
    removePersonHint: 'Cette personne n’aura plus accès à la ligne et ses heures ne compteront plus. Vous pourrez l’admettre de nouveau.',
    personRemoved: 'Retiré des répondants. L’acheminement des messages suivra d’ici 10 minutes.',
    guide: 'Guide de l’administrateur',
    device: {
      verified: 'Appareils vérifiés',
      partial: (n) => (n > 1 ? `${n} appareils non vérifiés` : 'Un appareil non vérifié'),
      unverified: 'Appareils pas encore vérifiés',
      none: 'Aucun appareil connecté',
    },
    howToVerify: {
      unverified: [
        'Dans Element, ouvrez votre salle personnelle avec le robot.',
        'Écrivez un mot, par exemple « vérifier ».',
        'Acceptez la demande de vérification, comparez les émojis et confirmez.',
      ],
      partial: [
        'Dans Element, sur un appareil déjà vérifié, ouvrez Paramètres, puis Sessions.',
        'Vérifiez chaque session non vérifiée, ou déconnectez celles que vous n’utilisez plus.',
        'Écrivez ensuite un mot dans votre salle personnelle avec le robot.',
      ],
      none: [
        'Ouvrez Element et connectez-vous à votre compte.',
        'Acceptez l’invitation à la salle personnelle du robot.',
        'Écrivez-y un mot et acceptez la demande de vérification.',
      ],
    },
    agreement: {
      signed: (day) => (day ? `Entente signée le ${day}` : 'Entente signée'),
      outdated: () => 'Entente à signer de nouveau',
      unsigned: () => 'Entente non signée',
    },
    howToSign: [
      'Dans Element, ouvrez votre salle personnelle avec le robot.',
      'Écrivez !entente et lisez l’entente de confidentialité.',
      'Signez en écrivant !signer suivi de votre prénom et de votre nom.',
    ],
    respondents: (n, todo, idle, silent) =>
      [`Répondants : ${n}`, todo ? `dont ${todo} à suivre` : '', idle ? `${idle} sans garde récente` : '',
        silent ? `${silent} ${silent > 1 ? 'n’ont' : 'n’a'} jamais répondu` : '']
        .filter(Boolean).join(', '),
    trackingTitle: 'Suivi des réponses',
    trackingLabel: 'Proposer aux répondants de compter leurs réponses',
    trackingHint: 'À l’enregistrement, le robot explique le suivi à chacun. Sauf si vous le rendez obligatoire, rien n’est compté pour une personne tant qu’elle ne l’a pas activé elle-même (Loi 25). Décocher efface tous les comptes.',
    trackingRequiredLabel: 'Obligatoire : compter les réponses de tous les répondants qui ont signé l’entente à jour',
    trackingRequiredHint: 'L’entente de confidentialité mentionne ce suivi : les répondants doivent la signer de nouveau, et le comptage commence pour chacun le jour de sa signature. Personne ne peut l’arrêter. Prévenez-les avant : à l’enregistrement, le robot leur écrit. Décocher efface les comptes de ceux qui ne l’avaient pas choisi.',
    trackingWhy: 'Pourquoi : des personnes nous écrivent quand elles ont besoin d’aide, et la coordination doit savoir qu’on leur répond vraiment. Ces comptes servent à prévoir des gardes tenues par des personnes qui répondent, à aider qui n’y arrive pas, et à retirer l’accès aux conversations aux personnes qui ne participent plus. Ils ne servent à rien d’autre.',
    tracking: {
      off: 'Suivi des réponses non activé',
      required: 'Suivi obligatoire, prévu par l’entente de confidentialité.',
      waiting: 'Le suivi commencera le jour où vous signerez l’entente à jour.',
      waitingTheirs: 'Suivi en attente de la signature de l’entente',
      offer: 'La coordination propose de compter les conversations reçues pendant vos gardes et celles auxquelles vous répondez. Rien n’est compté sans votre accord. Aucun message n’est gardé, seulement les comptes, pendant 60 jours. Vous pouvez arrêter quand vous voulez.',
      mine: (answered, received) => received
        ? `Vous avez répondu à ${answered} conversation${answered > 1 ? 's' : ''} sur ${received}`
        : 'Suivi activé : aucune conversation reçue pendant vos gardes',
      theirs: (answered, received, level) => {
        if (level) return `${t.tracking.levels[level]} : ${answered} sur ${received}`;
        return received ? `Trop peu pour juger : ${answered} sur ${received}` : 'Aucune conversation reçue';
      },
      since: (day) => (day ? `depuis le ${day}` : '60 jours'),
      levels: { active: 'Répond souvent', some: 'Répond parfois', never: 'Jamais répondu', unknown: 'Inconnu' },
      legend: 'Vert : au moins une conversation sur quatre. Jaune : moins. Rouge : aucune, sur au moins trois. Gris : pas de suivi (non activé ou entente non signée), ou trop peu pour juger.',
      whyTitle: 'Pourquoi ces comptes ?',
      chip: (label, n) => `${label} : ${n}`,
      start: 'Activer le suivi',
      stop: 'Arrêter le suivi et effacer les comptes',
      started: 'Suivi activé.',
      stopped: 'Suivi arrêté, comptes effacés.',
    },
    respondentsHint: (agreement) =>
      `Leurs gardes, la vérification de leurs appareils dans Element${agreement ? ' et la signature de l’entente de confidentialité' : ''}. Touchez un nom pour ouvrir son horaire.`,
    activity: {
      next: (day) => `Prochaine garde le ${day}`,
      last: (day) => `Dernière garde le ${day}`,
      idle: (day) => `Sans garde depuis le ${day}`,
      never: 'Aucune garde au calendrier',
    },
    seenBy: (agreement, counted) => {
      const seen = ['vos dates de garde', 'la vérification de vos appareils', agreement && 'la signature de l’entente', counted && 'vos comptes de réponses'].filter(Boolean);
      return `La coordination voit ${seen.slice(0, -1).join(', ')} et ${seen.at(-1)}, pour organiser la garde.`;
    },
    modeTitle: 'Comment les répondants choisissent leurs heures',
    modeFree: 'Heures libres (les plages servent de raccourcis)',
    modeBlocks: 'Plages fixes seulement',
    blocksTitle: 'Plages',
    blockLabel: 'Nom (facultatif)',
    addBlock: 'Ajouter une plage',
    dropBlock: 'Retirer cette plage',
    allDays: 'Aucun jour coché = tous les jours.',
    saveSettings: 'Enregistrer les réglages',
    settingsSaved: 'Réglages enregistrés.',
    myHours: 'Mes heures',
    team: 'Équipe',
    someone: 'Voir ou ajouter les heures de quelqu’un',
    open: 'Ouvrir',
    teamOnNow: (names) => `Répondent en ce moment : ${names}`,
    nobodyNow: 'Personne ne répond en ce moment',
    nobody: 'Personne',
    importTitle: 'Importer un agenda',
    importHint: 'Copie les plages d’un autre agenda. Seuls les noms et les heures sont repris. Les changements faits ensuite là-bas ne suivront pas.',
    importUrl: 'Adresse de l’agenda (Google : « adresse secrète au format iCal »)',
    importFile: 'ou un fichier .ics',
    importCheck: 'Vérifier',
    importRun: (n) => (n > 1 ? `Importer ${n} événements` : 'Importer 1 événement'),
    importFound: (events, upcoming) => `Événements trouvés : ${events}. Plages dans les 60 prochains jours : ${upcoming}.`,
    importPeople: (names) => `Personnes : ${names}`,
    importSkipped: (n, titles) => `Laissés de côté (le titre n’est pas un nom de répondant) : ${n}\n${titles}`,
    importZones: (names) => `Fuseaux horaires inconnus, lus à l’heure locale : ${names}`,
    importReplaced: (n) => `Déjà importés, qui seront remplacés : ${n}`,
    imported: 'Agenda importé.',
    errors: {
      not_allowed: 'Vous n’avez pas accès à cette ligne. Demandez à la coordination.',
      calendar_unavailable: 'L’agenda ne répond pas. Réessayez dans quelques minutes.',
      unknown_shift: 'Cette plage a changé entre-temps. La liste vient d’être mise à jour.',
      invalid_times: 'Vérifiez la date et les heures : la plage doit être à venir, dans les six prochains mois.',
      not_a_block: 'Choisissez une des plages proposées.',
      not_weekly: 'Cette série se change une date à la fois.',
      partly_done: 'Les nouvelles heures sont enregistrées, mais les anciennes sont restées. Retirez-les.',
      invalid_settings: 'Vérifiez les plages : chacune a un début et une fin, et il en faut au moins une pour les plages fixes.',
      tracking_required: 'Le suivi est obligatoire sur cette ligne : il ne peut pas être arrêté.',
      agreement_needed: 'Il faut d’abord configurer l’entente de confidentialité.',
      too_many_requests: 'Trop d’essais. Attendez quelques minutes.',
      unknown_person: 'Aucun compte à ce nom. Écrivez-le comme dans Element : @nom.',
      not_admitted: 'Admettez d’abord cette personne comme répondant.',
      bad_address: 'L’adresse doit commencer par https:// ou webcal://.',
      private_address: 'Cette adresse mène à un réseau privé : elle n’est pas permise. Utilisez un fichier.',
      unreachable: 'Impossible de lire cette adresse. Vérifiez-la, ou utilisez un fichier.',
      too_large: 'Le fichier est trop gros.',
      not_a_calendar: 'Ce n’est pas un agenda au format iCal (.ics).',
      nothing_found: 'Aucun événement dont le titre est le nom d’un répondant (@nom).',
      not_builtin: 'L’importation n’est offerte que pour l’agenda intégré.',
      other: 'Ça n’a pas fonctionné. Vérifiez votre connexion et réessayez.',
    },
    lineError: 'Aucune ligne avec horaire en libre-service pour ce nom. Demandez à la coordination.',
  },
  en: {
    locale: 'en-CA',
    title: 'My schedule',
    onNow: (end) => `You are on until ${end}`,
    next: (day, range) => `Next: ${day}, ${range}`,
    none: 'No hours coming up',
    noneHint: 'Tap a day to add yourself.',
    otherOnNow: (end) => `On until ${end}`,
    otherNoneHint: 'Tap a day to add hours.',
    someoneElse: (name) => `You are changing the schedule of ${name}`,
    line: 'Line',
    weekOf: (day) => `Week of ${day}`,
    more: 'Show 4 more weeks',
    addHours: 'Add hours',
    addOn: (day) => `Add hours on ${day}`,
    newShift: 'Add hours',
    editShift: 'Change hours',
    date: 'Date',
    from: 'From',
    to: 'To',
    nextDay: 'Ends the next day.',
    weekly: 'Repeat every week',
    until: 'Until (empty = no end)',
    repeats: 'repeats',
    nextMorning: 'into the next day',
    scopeOne: 'This date only',
    scopeFollowing: 'This date and later',
    notWeekly: 'This series does not repeat once a week, so hours are changed one date at a time. You can still remove it from this date on.',
    skipped: 'Dates already removed from this series will come back.',
    save: 'Save',
    saving: 'Saving…',
    remove: 'Remove',
    keep: 'Change nothing',
    close: 'Close',
    saved: 'Saved. Message routing follows within 10 minutes.',
    removed: 'Removed. Message routing follows within 10 minutes.',
    uncovered: (periods) => `Nobody would be answering:\n${periods}`,
    saveAnyway: 'Save anyway',
    removeAnyway: 'Remove anyway',
    overlap: (periods) => `You already have hours then:\n${periods}`,
    pickBlock: 'Choose a block.',
    noBlock: 'No block that day. Choose another date.',
    fill: 'Fill in the date, start and end.',
    adminTitle: 'Settings (administrator)',
    notAdmitted: 'This person is not a respondent of this line.',
    admit: 'Admit as a respondent',
    admitted: 'Admitted as a respondent.',
    removePerson: 'Remove from respondents',
    removePersonHint: 'This person loses access to the line and their hours stop counting. You can admit them again.',
    personRemoved: 'Removed from respondents. Message routing follows within 10 minutes.',
    guide: 'Administrator’s guide',
    device: {
      verified: 'Devices verified',
      partial: (n) => (n > 1 ? `${n} devices not verified` : 'One device not verified'),
      unverified: 'Devices not verified yet',
      none: 'No device signed in',
    },
    howToVerify: {
      unverified: [
        'In Element, open your personal room with the bot.',
        'Write a word, for example “verify”.',
        'Accept the verification request, compare the emoji and confirm.',
      ],
      partial: [
        'In Element, on a device that is already verified, open Settings, then Sessions.',
        'Verify each unverified session, or sign out the ones you no longer use.',
        'Then write a word in your personal room with the bot.',
      ],
      none: [
        'Open Element and sign in to your account.',
        'Accept the invitation to the bot’s personal room.',
        'Write a word there and accept the verification request.',
      ],
    },
    agreement: {
      signed: (day) => (day ? `Agreement signed on ${day}` : 'Agreement signed'),
      outdated: () => 'Agreement to sign again',
      unsigned: () => 'Agreement not signed',
    },
    howToSign: [
      'In Element, open your personal room with the bot.',
      'Write !agreement and read the confidentiality agreement.',
      'Sign by writing !sign followed by your first and last name.',
    ],
    respondents: (n, todo, idle, silent) =>
      [`Respondents: ${n}`, todo ? `${todo} to follow up` : '', idle ? `${idle} without a recent shift` : '', silent ? `${silent} never answered` : '']
        .filter(Boolean).join(', '),
    trackingTitle: 'Answer tracking',
    trackingLabel: 'Offer respondents to have their answers counted',
    trackingHint: 'When saved, the bot explains the tracking to each of them. Unless you make it required, nothing is counted for a person until they turn it on themselves (Law 25). Unticking erases all counts.',
    trackingRequiredLabel: 'Required: count the answers of every respondent who signed the current agreement',
    trackingRequiredHint: 'The confidentiality agreement mentions this tracking: respondents must sign it again, and counting starts for each of them on the day they sign. No one can stop it. Tell them beforehand: when saved, the bot writes to them. Unticking erases the counts of those who had not chosen it.',
    trackingWhy: 'Why: people write to us when they need help, and the coordinators need to know they really get an answer. The counts are used to schedule people who answer, to help anyone who is struggling, and to withdraw access to conversations from those who no longer take part. They are used for nothing else.',
    tracking: {
      off: 'Answer tracking not turned on',
      required: 'Tracking is required, as the confidentiality agreement says.',
      waiting: 'Tracking will start the day you sign the current agreement.',
      waitingTheirs: 'Tracking waiting for the agreement to be signed',
      offer: 'The coordinators propose to count the conversations received while you are on duty and those you answer. Nothing is counted without your agreement. No message is kept, only the counts, for 60 days. You can stop whenever you like.',
      mine: (answered, received) => received
        ? `You answered ${answered} of ${received} conversation${received > 1 ? 's' : ''}`
        : 'Tracking on: no conversation received while you were on duty',
      theirs: (answered, received, level) => {
        if (level) return `${t.tracking.levels[level]}: ${answered} of ${received}`;
        return received ? `Too few to judge: ${answered} of ${received}` : 'No conversation received';
      },
      since: (day) => (day ? `since ${day}` : 'past 60 days'),
      levels: { active: 'Answers often', some: 'Answers sometimes', never: 'Never answered', unknown: 'Unknown' },
      legend: 'Green: at least one conversation in four. Yellow: fewer. Red: none, of at least three. Grey: not counted (not turned on or agreement not signed), or too few to judge.',
      whyTitle: 'Why these counts?',
      chip: (label, n) => `${label}: ${n}`,
      start: 'Turn tracking on',
      stop: 'Stop tracking and erase the counts',
      started: 'Tracking is on.',
      stopped: 'Tracking stopped, counts erased.',
    },
    respondentsHint: (agreement) =>
      `Their shifts, whether their devices are verified in Element${agreement ? ' and the confidentiality agreement signed' : ''}. Tap a name to open their schedule.`,
    activity: {
      next: (day) => `Next shift on ${day}`,
      last: (day) => `Last shift on ${day}`,
      idle: (day) => `No shift since ${day}`,
      never: 'No shift in the calendar',
    },
    seenBy: (agreement, counted) => {
      const seen = ['the dates of your shifts', 'whether your devices are verified', agreement && 'whether you signed the agreement', counted && 'your answer counts'].filter(Boolean);
      return `The coordinators see ${seen.slice(0, -1).join(', ')} and ${seen.at(-1)}, to organise the schedule.`;
    },
    modeTitle: 'How respondents pick their hours',
    modeFree: 'Any hours (blocks are shortcuts)',
    modeBlocks: 'Fixed blocks only',
    blocksTitle: 'Blocks',
    blockLabel: 'Name (optional)',
    addBlock: 'Add a block',
    dropBlock: 'Remove this block',
    allDays: 'No day ticked = every day.',
    saveSettings: 'Save settings',
    settingsSaved: 'Settings saved.',
    myHours: 'My hours',
    team: 'Team',
    someone: 'See or add someone’s hours',
    open: 'Open',
    teamOnNow: (names) => `On right now: ${names}`,
    nobodyNow: 'Nobody is on right now',
    nobody: 'Nobody',
    importTitle: 'Import a calendar',
    importHint: 'Copies the hours from another calendar. Only names and times come over. Later changes there will not follow.',
    importUrl: 'Calendar address (Google: “secret address in iCal format”)',
    importFile: 'or an .ics file',
    importCheck: 'Check',
    importRun: (n) => (n > 1 ? `Import ${n} events` : 'Import 1 event'),
    importFound: (events, upcoming) => `Events found: ${events}. Shifts in the next 60 days: ${upcoming}.`,
    importPeople: (names) => `People: ${names}`,
    importSkipped: (n, titles) => `Left out (the title is not a respondent’s name): ${n}\n${titles}`,
    importZones: (names) => `Unknown time zones, read as local time: ${names}`,
    importReplaced: (n) => `Imported before, will be replaced: ${n}`,
    imported: 'Calendar imported.',
    errors: {
      not_allowed: 'You have no access to this line. Please ask a coordinator.',
      calendar_unavailable: 'The calendar is not answering. Try again in a few minutes.',
      unknown_shift: 'These hours changed in the meantime. The list is now up to date.',
      invalid_times: 'Check the date and times: the hours must be in the future, within six months.',
      not_a_block: 'Choose one of the blocks.',
      not_weekly: 'This series is changed one date at a time.',
      partly_done: 'The new hours are saved, but the old ones stayed. Please remove them.',
      invalid_settings: 'Check the blocks: each needs a start and an end, and fixed blocks need at least one.',
      tracking_required: 'Tracking is required on this line: it cannot be stopped.',
      agreement_needed: 'The confidentiality agreement has to be set up first.',
      too_many_requests: 'Too many attempts. Wait a few minutes.',
      unknown_person: 'No account with that name. Write it as in Element: @name.',
      not_admitted: 'Admit this person as a respondent first.',
      bad_address: 'The address must start with https:// or webcal://.',
      private_address: 'That address leads to a private network, which is not allowed. Use a file instead.',
      unreachable: 'That address could not be read. Check it, or use a file.',
      too_large: 'The file is too large.',
      not_a_calendar: 'This is not an iCal (.ics) calendar.',
      nothing_found: 'No event is titled with a respondent’s name (@name).',
      not_builtin: 'Import is only offered for the built-in calendar.',
      other: 'That did not work. Check your connection and try again.',
    },
    lineError: 'No line with self-scheduling for this name. Please ask a coordinator.',
  },
};

const EXPIRED = [
  'Ce lien n’est plus valide. Écrivez !cedule au robot pour en recevoir un nouveau.',
  'This link no longer works. Send !schedule to the bot to get a new one.',
];

const $ = (id) => document.getElementById(id);
const sheet = $('sheet');

let t = TEXT.fr;
let state = null;
let weeksShown = 4;
let editing = null; // the shift open in the sheet, or null for a new one
let view = 'person'; // or 'team', for administrators
let person = null; // someone an administrator chose, instead of the one the link was made for
let team = null;

/* ---- dates: the server sends local dates and times, which are never converted here ---- */

const asDate = (iso) => new Date(`${iso}T12:00:00Z`);
const toIso = (date) => date.toISOString().slice(0, 10);
const addDays = (iso, days) => toIso(new Date(asDate(iso).getTime() + days * 86400000));
const daysBetween = (a, b) => Math.round((asDate(b) - asDate(a)) / 86400000);
const weekday = (iso) => ((asDate(iso).getUTCDay() + 6) % 7) + 1; // 1 = Monday
const monday = (iso) => addDays(iso, 1 - weekday(iso));
const format = (iso, options) => new Intl.DateTimeFormat(t.locale, { timeZone: 'UTC', ...options }).format(asDate(iso));
const longDay = (iso) => format(iso, { weekday: 'long', day: 'numeric', month: 'long' });
const shortDay = (iso) => format(iso, { weekday: 'short', day: 'numeric', month: 'short' });
const minutes = (hhmm) => Number(hhmm.slice(0, 2)) * 60 + Number(hhmm.slice(3));

function clock(hhmm) {
  if (t === TEXT.fr) {
    const [h, m] = hhmm.split(':');
    // unbreakable: "9 h 30" stays on one line
    return m === '00' ? `${Number(h)}\u00a0h` : `${Number(h)}\u00a0h\u00a0${m}`;
  }
  return hhmm.replace(/^0/, '');
}

// the word joiner: a line may otherwise break after a dash
const range = (p) => `${clock(p.start)}\u00a0–\u2060\u00a0${clock(p.end)}`;

/* ---- server ---- */

async function call(path, body) {
  const options = { headers: { Authorization: `Bearer ${location.hash.slice(1)}` }, cache: 'no-store' };
  if (body) {
    options.method = 'POST';
    options.headers['Content-Type'] = 'application/json';
    options.body = JSON.stringify(body);
  }
  let response;
  let data = {};
  try {
    response = await fetch(path, options);
    data = await response.json();
  } catch {
    if (!response) return { ok: false, error: 'other' };
    // a proxy in front of the bot may refuse a big file with a page of its own
    if (response.status === 413) data = { error: 'too_large' };
  }
  if (response.status === 401) showMessage(EXPIRED);
  return { ok: response.ok, error: response.ok ? null : data.error || 'other', data };
}

const errorText = (code) => t.errors[code] || t.errors.other;

function showMessage(lines) {
  if (sheet.open) sheet.close();
  $('app').hidden = true;
  const box = $('message');
  box.replaceChildren(...lines.map((line) => element('p', null, line)));
  box.hidden = false;
}

// Someone an administrator opened who is not (or no longer) a respondent of the line: nothing can be added
const outsider = () => state.admin && !state.self && !state.admitted;

// Changes go under the chosen person's name
const forPerson = () => (person ? { person } : {});

async function load(line) {
  const wanted = line ?? state?.line;
  const query = new URLSearchParams({ ...(wanted ? { line: wanted } : {}), ...forPerson() });
  const answer = await call(`/cedule/api/state?${query}`);
  if (!answer.ok) {
    if (answer.error === 'link_expired') return false;
    if (!state) {
      showMessage([errorText(answer.error)]);
      return false;
    }
    // keep showing what we had, on the line it belongs to
    toast(errorText(answer.error));
    $('line').value = state.line;
    return false;
  }
  const first = !state;
  state = answer.data;
  t = TEXT[state.language] || TEXT.fr;
  // an administrator with no hours of their own came to look after the others'
  if (first && state.admin && state.self && !state.shifts.length) view = 'team';
  if (!state.admin) view = 'person';
  if (view === 'team') await loadTeam();
  render();
  return true;
}

async function loadTeam() {
  const answer = await call(`/cedule/api/team?line=${state.line}`);
  if (answer.ok) team = answer.data;
  else {
    toast(errorText(answer.error));
    view = 'person';
  }
}

// "@bob:example.org" is "bob" on the bot's own server
function shortName(user) {
  const server = team?.server ? `:${team.server}` : null;
  const name = server && user.endsWith(server) ? user.slice(0, -server.length) : user;
  return name.replace(/^@/, '');
}

/* ---- where people stand: their Element devices and the confidentiality agreement ---- */

const deviceText = (standing) => {
  const text = t.device[standing.status];
  return typeof text === 'function' ? text(standing.unverified) : text;
};

const agreementText = (standing) => t.agreement[standing.status](
  standing.signed_on ? format(standing.signed_on, { day: 'numeric', month: 'long', year: 'numeric' }) : null,
);

// One of the shown person's standings. The steps are only for the person themselves: nobody can do them for another.
function renderStanding(box, standing, done, text, steps) {
  box.hidden = view === 'team' || !standing || outsider();
  if (box.hidden) return;
  const todo = standing.status !== done;
  box.classList.toggle('todo', todo);
  const parts = [element('p', 'standing', text(standing))];
  if (todo && state.self) {
    const list = element('ol');
    list.append(...steps(standing).map((step) => element('li', null, step)));
    parts.push(list);
  }
  box.replaceChildren(...parts);
}

function renderStandings() {
  renderStanding($('devices'), state.verification, 'verified', deviceText, (s) => t.howToVerify[s.status]);
  // absent when the server has no agreement
  renderStanding($('agreement'), state.agreement, 'signed', agreementText, () => t.howToSign);
}

// A day of the schedule, with the year only when it is not this one
const activityDay = (iso) => format(iso, { day: 'numeric', month: 'long', ...(iso.slice(0, 4) === state.today.slice(0, 4) ? {} : { year: 'numeric' }) });

// What to say of someone's shifts, as worked out from the calendar: idle, else the next one, else the last one
const activityText = (activity) => {
  if (activity.idle) return activity.last ? t.activity.idle(activityDay(activity.last)) : t.activity.never;
  return activity.next ? t.activity.next(activityDay(activity.next)) : t.activity.last(activityDay(activity.last));
};

// When an administrator opens someone's hours. The headline already gives the next shift.
function renderActivity() {
  const activity = state.activity;
  const box = $('activity');
  box.hidden = view === 'team' || !activity || outsider() || !(activity.idle || activity.last);
  if (box.hidden) return;
  box.classList.toggle('todo', activity.idle);
  box.replaceChildren(element('p', 'standing', activity.idle ? activityText(activity) : t.activity.last(activityDay(activity.last))));
}

// Answers counted, for a person who switched it on: "3 of 10 … since 2 December"
const countsText = (tracking, of) => {
  const counts = of(tracking.answered, tracking.received, tracking.level);
  return `${counts} (${t.tracking.since(tracking.since && activityDay(tracking.since))})`;
};

// The colour of someone's answering, always with words beside it
function dot(level) {
  const node = element('span', `dot ${level || 'unknown'}`);
  node.setAttribute('aria-hidden', 'true');
  return node;
}

// Only the person can switch the counting of their answers on or off (Law 25)
async function setTracking(active) {
  const answer = await call('/cedule/api/tracking', { line: state.line, active });
  if (!answer.ok) {
    toast(errorText(answer.error));
    return;
  }
  toast(active ? t.tracking.started : t.tracking.stopped);
  await load();
}

function renderTracking() {
  const tracking = state.tracking;
  const box = $('tracking');
  box.hidden = view === 'team' || !tracking || outsider();
  if (box.hidden) return;
  const offer = state.self && !tracking.active && !tracking.required;
  box.classList.toggle('offer', offer);
  // required: counted from the day the agreement is signed, and no choice to make
  const idle = tracking.required ? (state.self ? t.tracking.waiting : t.tracking.waitingTheirs) : t.tracking.off;
  const standing = element('p', 'standing', tracking.active ? countsText(tracking, state.self ? t.tracking.mine : t.tracking.theirs) : idle);
  standing.prepend(dot(tracking.level));
  const parts = [standing];
  if (tracking.required) parts.push(element('p', null, t.tracking.required));
  // the purpose is said before asking, and stays at hand afterwards
  if (offer) parts.push(element('p', null, t.trackingWhy), element('p', null, t.tracking.offer));
  else if (state.self) {
    const why = element('details');
    why.append(element('summary', null, t.tracking.whyTitle), element('p', null, t.trackingWhy));
    parts.push(why);
  }
  if (state.self && !tracking.required) {
    const button = element('button', 'secondary', tracking.active ? t.tracking.stop : t.tracking.start);
    button.type = 'button';
    button.addEventListener('click', () => setTracking(!tracking.active));
    parts.push(button);
  }
  box.replaceChildren(...parts);
}

// For administrators, in the team view: the line's respondents and where each one stands
function renderRespondents() {
  const list = (view === 'team' && team?.respondents) || [];
  $('respondents').hidden = !list.length;
  if (!list.length) return;
  const pending = (r) => (r.verification && r.verification.status !== 'verified') || (r.agreement && r.agreement.status !== 'signed');
  const idle = (r) => Boolean(r.activity?.idle);
  const level = (r) => r.tracking?.level || 'unknown';
  const silent = (r) => level(r) === 'never';
  $('respondents-title').textContent = t.respondents(list.length, list.filter(pending).length, list.filter(idle).length, list.filter(silent).length);
  $('respondents-hint').textContent = t.respondentsHint(list.some((r) => r.agreement));
  const counted = list.some((r) => r.tracking);
  $('respondents-legend').hidden = !counted;
  if (counted) {
    $('respondents-levels').replaceChildren(...['active', 'some', 'never', 'unknown'].map((name) => {
      const chip = element('li', `level ${name}`, t.tracking.chip(t.tracking.levels[name], list.filter((r) => level(r) === name).length));
      chip.prepend(dot(name));
      return chip;
    }));
    $('respondents-legend-text').textContent = t.tracking.legend;
  }
  // green, yellow, grey, red; then those without a recent shift last: the ones to count on come first
  const rank = (r) => ['active', 'some', 'unknown', 'never'].indexOf(level(r));
  $('respondent-list').replaceChildren(...[...list].sort((a, b) => rank(a) - rank(b) || idle(a) - idle(b)).map((r) => {
    const button = element('button');
    button.type = 'button';
    const name = element('span', null, shortName(r.user));
    if (r.tracking) name.prepend(dot(r.tracking.level));
    const who = element('span', 'who');
    who.append(name);
    if (r.activity) who.append(element('small', idle(r) ? 'todo' : 'fine', activityText(r.activity)));
    if (r.tracking) {
      const text = r.tracking.active ? countsText(r.tracking, t.tracking.theirs) : r.tracking.required ? t.tracking.waitingTheirs : t.tracking.off;
      who.append(element('small', r.tracking.level ? `level ${r.tracking.level}` : 'fine', text));
    }
    const states = element('span', 'states');
    if (r.verification) {
      states.append(element('small', r.verification.status === 'verified' ? 'fine' : 'todo', deviceText(r.verification)));
    }
    if (r.agreement) {
      states.append(element('small', r.agreement.status === 'signed' ? 'fine' : 'todo', agreementText(r.agreement)));
    }
    button.append(who, states);
    button.addEventListener('click', () => choose(r.user));
    const item = element('li');
    item.append(button);
    return item;
  }));
}

/* ---- the list ---- */

function element(tag, className, text) {
  const node = document.createElement(tag);
  if (className) node.className = className;
  if (text !== undefined) node.textContent = text;
  return node;
}

function render() {
  document.documentElement.lang = state.language;
  document.title = t.title;
  document.querySelectorAll('[data-t]').forEach((node) => { node.textContent = t[node.dataset.t]; });
  $('close').setAttribute('aria-label', t.close);
  if (!state.line) {
    showMessage([t.lineError]);
    return;
  }
  $('message').hidden = true;
  $('app').hidden = false;

  const inTeam = view === 'team';
  $('someone-else').hidden = state.self || inTeam;
  $('someone-else').textContent = t.someoneElse(state.target);
  $('views').hidden = !state.admin;
  $('view-person').textContent = state.self ? t.myHours : shortName(state.target);
  document.querySelector(`input[name="view"][value="${view}"]`).checked = true;
  $('choose').hidden = !inTeam;
  $('people').replaceChildren(...(team?.people || []).map((user) => new Option(shortName(user), user)));
  $('not-admitted').hidden = inTeam || !outsider();
  $('add').parentElement.hidden = inTeam || outsider() || $('admin').open;
  renderHeadline();
  renderStandings();
  renderActivity();
  renderTracking();
  renderRespondents();
  // respondents are told what the coordinators see about them
  $('seen-by').hidden = !state.self || view === 'team' || !state.line;
  $('seen-by').textContent = t.seenBy(Boolean(state.agreement), Boolean(state.tracking?.active));
  renderLines();
  renderDays();
  renderAdmin();
}

// The shifts on screen: the person's, or everyone's
const shown = () => (view === 'team' ? team.shifts : state.shifts);

const isRunning = (s) => {
  const now = minutes(state.now);
  const started = s.date < state.today || (s.date === state.today && minutes(s.start) <= now);
  return started && (s.end_date > state.today || (s.end_date === state.today && minutes(s.end) > now));
};

function renderHeadline() {
  const now = minutes(state.now);
  if (view === 'team') {
    const names = [...new Set(team.shifts.filter(isRunning).map((s) => shortName(s.person)))];
    $('lamp').classList.toggle('on', names.length > 0);
    $('headline').textContent = names.length ? t.teamOnNow(names.join(', ')) : t.nobodyNow;
    $('subline').textContent = '';
    return;
  }
  const running = state.shifts.find(isRunning);
  const next = state.shifts
    .filter((s) => s.date > state.today || (s.date === state.today && minutes(s.start) > now))
    .sort((a, b) => (a.date + a.start).localeCompare(b.date + b.start))[0];
  $('lamp').classList.toggle('on', Boolean(running));
  const after = next ? t.next(shortDay(next.date), range(next)) : '';
  if (running) {
    $('headline').textContent = (state.self ? t.onNow : t.otherOnNow)(clock(running.end));
    $('subline').textContent = after;
  } else if (next) {
    $('headline').textContent = after;
    $('subline').textContent = '';
  } else {
    $('headline').textContent = t.none;
    $('subline').textContent = state.self ? t.noneHint : outsider() ? '' : t.otherNoneHint;
  }
}

function renderLines() {
  const several = state.lines.length > 1;
  $('line-picker').hidden = !several;
  $('line-name').hidden = several;
  $('line-name').textContent = state.lines[0]?.name || '';
  $('line').replaceChildren(...state.lines.map((l) => new Option(l.name, l.id, false, l.id === state.line)));
}

function segment(from, to) {
  const node = element('span', 'segment');
  node.style.left = `${(from / 1440) * 100}%`;
  node.style.width = `${(Math.max(to - from, 0) / 1440) * 100}%`;
  return node;
}

function dayRow(iso) {
  const inTeam = view === 'team';
  const row = element('li', iso === state.today ? 'day today' : 'day');
  // in the team view a day is only shown: hours are added under someone's name, once they are a respondent
  const fixed = inTeam || outsider();
  const add = element(fixed ? 'div' : 'button', 'day-add');
  if (!fixed) {
    add.type = 'button';
    add.setAttribute('aria-label', t.addOn(longDay(iso)));
  }
  const date = element('span', 'date');
  date.append(element('b', null, String(asDate(iso).getUTCDate())), element('span', null, format(iso, { weekday: 'short' })));
  const track = element('span', 'track');
  for (const s of shown()) {
    if (s.date === iso) track.append(segment(minutes(s.start), s.end_date > iso ? 1440 : minutes(s.end)));
    else if (s.date < iso && s.end_date === iso) track.append(segment(0, minutes(s.end)));
  }
  if (iso === state.today) {
    const now = element('span', 'now');
    now.style.left = `${(minutes(state.now) / 1440) * 100}%`;
    track.append(now);
  }
  add.append(date, track, element('span', 'plus', fixed ? '' : '+'));
  if (!fixed) add.addEventListener('click', () => openSheet(null, iso));

  const list = element('ul', 'shifts');
  const today = shown().filter((s) => s.date === iso).sort((a, b) => a.start.localeCompare(b.start));
  for (const s of today) {
    const chip = element('button', 'chip', inTeam ? shortName(s.person) : range(s));
    chip.type = 'button';
    const extras = [inTeam ? range(s) : '', s.end_date > s.date ? t.nextMorning : '', s.recurring ? t.repeats : ''].filter(Boolean);
    if (extras.length) chip.append(element('small', null, extras.join(', ')));
    chip.addEventListener('click', () => (inTeam ? choose(s.person) : openSheet(s, s.date)));
    const item = element('li');
    item.append(chip);
    list.append(item);
  }
  const covered = shown().some((s) => s.date === iso || (s.date < iso && s.end_date === iso));
  if (inTeam && !covered) list.append(element('li', 'nobody', t.nobody));
  row.append(add, list);
  return row;
}

function renderDays() {
  // A shift that began yesterday and is still running keeps its day
  const first = shown().reduce((day, s) => (s.date < day ? s.date : day), state.today);
  const end = addDays(monday(state.today), weeksShown * 7);
  const weeks = [];
  for (let day = first; day < end && day <= state.horizon;) {
    const start = monday(day);
    const week = element('section', 'week');
    const head = element('div', 'week-head');
    const scale = element('div', 'scale');
    scale.setAttribute('aria-hidden', 'true');
    scale.append(...['06:00', '12:00', '18:00'].map((h) => element('span', null, clock(h))));
    head.append(element('h2', null, t.weekOf(format(start, { day: 'numeric', month: 'long' }))), scale);
    const days = element('ul', 'days');
    for (; day < addDays(start, 7) && day <= state.horizon; day = addDays(day, 1)) days.append(dayRow(day));
    week.append(head, days);
    weeks.push(week);
  }
  $('weeks').replaceChildren(...weeks);
  $('more').hidden = end > state.horizon;
}

/* ---- adding and changing ---- */

const scopeValue = () => $('shift-form').elements.scope.value;

// The dates of a shift's series from that shift on
const seriesDates = (shift) => state.shifts
  .filter((s) => s.series === shift.series && s.original_date >= shift.original_date)
  .map((s) => s.original_date)
  .sort();

// Days between each date and the one before
const gaps = (dates) => dates.slice(1).map((date, i) => daysBetween(dates[i], date));

// The same rule as the server: a series on several weekdays cannot be rewritten as a weekly one
const isWeekly = (shift) => gaps(seriesDates(shift)).every((days) => days > 0 && days % 7 === 0);
const hasSkips = (shift) => gaps(seriesDates(shift)).some((days) => days > 7);

// The last date of a series that ends, empty when it goes on to the horizon
function seriesEnd(shift) {
  const last = seriesDates(shift).pop() || shift.date;
  return daysBetween(last, state.horizon) > 14 ? last : '';
}

function blocksOn(iso) {
  return state.settings.blocks.filter((b) => !b.days.length || b.days.includes(weekday(iso)));
}

const fixedBlocks = () => state.settings.mode === 'blocks' && !state.admin;

function openSheet(shift, date) {
  editing = shift;
  const form = $('shift-form');
  form.reset();
  $('sheet-title').textContent = shift ? `${t.editShift}, ${shortDay(shift.date)}` : t.newShift;
  $('date').value = date;
  $('date').min = shift && shift.date < state.today ? shift.date : state.today;
  $('date').max = state.horizon;
  $('start').value = shift ? shift.start : '';
  $('end').value = shift ? shift.end : '';
  $('scope').hidden = !shift?.recurring;
  $('remove').hidden = !shift;
  updateSheet();
  clearProblem();
  sheet.showModal();
}

function updateSheet() {
  const following = Boolean(editing?.recurring) && scopeValue() === 'following';
  const weeklyPossible = !following || isWeekly(editing);
  // one date of a series stays a single date; "and later" stays weekly
  $('weekly-row').hidden = Boolean(editing?.recurring);
  if (editing?.recurring) $('weekly').checked = following;
  $('until-row').hidden = !$('weekly').checked || !weeklyPossible;
  if (following && !$('until').value) $('until').value = seriesEnd(editing);
  $('date').disabled = following;
  if (following) $('date').value = editing.date;
  $('until').min = $('date').value;

  const note = following && !weeklyPossible ? t.notWeekly : following && hasSkips(editing) ? t.skipped : '';
  $('note').textContent = note;
  $('note').hidden = !note;
  $('save').hidden = !weeklyPossible;
  $('times').hidden = fixedBlocks() || !weeklyPossible;
  $('next-day').hidden = !($('start').value && $('end').value && $('end').value <= $('start').value) || $('times').hidden;
  renderQuick(weeklyPossible);
}

function renderQuick(shown) {
  const blocks = shown && $('date').value ? blocksOn($('date').value) : [];
  const buttons = blocks.map((block) => {
    const button = element('button', null, block.label || range(block));
    button.type = 'button';
    if (block.label) button.append(element('small', null, range(block)));
    button.setAttribute('aria-pressed', String($('start').value === block.start && $('end').value === block.end));
    button.addEventListener('click', () => {
      $('start').value = block.start;
      $('end').value = block.end;
      clearProblem();
      updateSheet();
    });
    return button;
  });
  if (!buttons.length && shown && fixedBlocks()) buttons.push(element('p', 'hint', t.noBlock));
  $('quick').replaceChildren(...buttons);
}

function clearProblem() {
  $('problem').hidden = true;
  $('confirm').hidden = true;
  $('actions').hidden = false;
}

function showProblem(text) {
  $('problem').textContent = text;
  $('problem').hidden = false;
  $('problem').scrollIntoView({ block: 'nearest' });
}

const periodList = (periods) => periods.map((p) => `${shortDay(p.date)}, ${range(p)}`).join('\n');

function toast(text) {
  $('toast').textContent = text;
  clearTimeout(toast.timer);
  toast.timer = setTimeout(() => { $('toast').textContent = ''; }, 6000);
}

// Sends a change; when the server asks for a confirmation, shows what would be left uncovered
async function submit(path, body, removal) {
  const buttons = sheet.querySelectorAll('button');
  buttons.forEach((b) => { b.disabled = true; });
  if (!removal) $('save').textContent = t.saving;
  const answer = await call(path, body);
  buttons.forEach((b) => { b.disabled = false; });
  $('save').textContent = t.save;

  if (answer.ok) {
    sheet.close();
    toast(removal ? t.removed : t.saved);
    await load();
    return;
  }
  if (answer.error === 'uncovered') {
    showProblem(t.uncovered(periodList(answer.data.periods)));
    $('actions').hidden = true;
    $('confirm').hidden = false;
    $('confirm-yes').textContent = removal ? t.removeAnyway : t.saveAnyway;
    $('confirm-yes').onclick = () => {
      clearProblem();
      submit(path, { ...body, confirm: true }, removal);
    };
    return;
  }
  showProblem(answer.error === 'overlap' ? t.overlap(periodList(answer.data.periods)) : errorText(answer.error));
  if (answer.error === 'unknown_shift' || answer.error === 'partly_done') {
    $('actions').hidden = true;
    await load();
  }
}

$('shift-form').addEventListener('submit', (event) => {
  event.preventDefault();
  clearProblem();
  const date = $('date').value;
  const start = $('start').value;
  const end = $('end').value;
  if (!date || !start || !end) {
    showProblem(fixedBlocks() ? t.pickBlock : t.fill);
    return;
  }
  const weekly = $('weekly').checked;
  submit('/cedule/api/save', {
    ...forPerson(),
    line: state.line,
    date,
    start,
    end,
    weekly,
    until: weekly && $('until').value ? $('until').value : null,
    replaces: editing ? { id: editing.id, scope: editing.recurring ? scopeValue() : 'one' } : null,
  });
});

$('remove').addEventListener('click', () => {
  clearProblem();
  submit('/cedule/api/remove', { ...forPerson(), line: state.line, id: editing.id, scope: editing.recurring ? scopeValue() : 'one' }, true);
});

$('confirm-no').addEventListener('click', () => sheet.close());
$('close').addEventListener('click', () => sheet.close());
// A tap on the dimmed background closes the sheet
sheet.addEventListener('click', (event) => { if (event.target === sheet) sheet.close(); });
for (const id of ['date', 'start', 'end', 'weekly']) {
  $(id).addEventListener('change', () => { clearProblem(); updateSheet(); });
}
$('scope').addEventListener('change', () => { clearProblem(); updateSheet(); });
$('add').addEventListener('click', () => openSheet(null, state.today));
$('more').addEventListener('click', () => { weeksShown += 4; renderDays(); });
$('line').addEventListener('change', () => { weeksShown = 4; load(Number($('line').value)); });

/* ---- the team, for administrators ---- */

async function choose(user) {
  const before = { person, view };
  person = user;
  view = 'person';
  weeksShown = 4;
  if (await load()) {
    $('person-name').value = '';
    window.scrollTo(0, 0);
  } else ({ person, view } = before);
}

$('choose').addEventListener('submit', (event) => {
  event.preventDefault();
  const name = $('person-name').value.trim().toLowerCase();
  if (!name) return;
  const typed = name.startsWith('@') ? name : `@${name}`;
  // a name picked from the list, or typed short, is completed by what the team already knows
  choose(team.people.find((user) => user === typed || `@${shortName(user)}` === typed) || typed);
});

$('views').addEventListener('change', async () => {
  view = document.querySelector('input[name="view"]:checked').value;
  weeksShown = 4;
  if (view === 'team') await loadTeam();
  render();
});

/* ---- settings, for administrators ---- */

function blockRow(block) {
  const row = element('li');
  const label = element('input', 'label');
  label.value = block.label;
  label.maxLength = 40;
  label.placeholder = t.blockLabel;
  label.setAttribute('aria-label', t.blockLabel);
  const times = ['start', 'end'].map((name) => {
    const input = element('input', name);
    input.type = 'time';
    input.required = true;
    input.value = block[name];
    input.setAttribute('aria-label', name === 'start' ? t.from : t.to);
    return input;
  });
  const days = element('div', 'weekdays');
  days.title = t.allDays;
  for (let day = 1; day <= 7; day += 1) {
    const box = element('input');
    box.type = 'checkbox';
    box.value = day;
    box.checked = block.days.includes(day);
    const wrap = element('label');
    wrap.append(box, element('span', null, format(addDays('2024-01-01', day - 1), { weekday: 'short' })));
    days.append(wrap);
  }
  const drop = element('button', 'drop', t.dropBlock);
  drop.type = 'button';
  drop.addEventListener('click', () => row.remove());
  row.append(label, ...times, days, element('p', 'hint label', t.allDays), drop);
  return row;
}

function renderAdmin() {
  $('admin').hidden = !state.admin;
  if (!state.admin) return;
  $('guide').href = state.language === 'en' ? '/cedule/help' : '/cedule/aide';
  $('person-row').hidden = state.self || view === 'team' || !state.admitted;
  confirmRemoval(false);
  $('import').hidden = !state.builtin;
  $('settings').elements.mode.value = state.settings.mode;
  $('settings').elements.tracking.checked = state.settings.tracking;
  $('settings').elements.trackingRequired.checked = state.settings.tracking_required;
  showRequiredOption();
  $('block-list').replaceChildren(...state.settings.blocks.map(blockRow));
}

// The requirement only makes sense once the counting is offered at all
function showRequiredOption() {
  const { tracking, trackingRequired } = $('settings').elements;
  if (!tracking.checked) trackingRequired.checked = false;
  $('tracking-required').hidden = !tracking.checked;
}

$('settings').elements.tracking.addEventListener('change', showRequiredOption);

$('add-block').addEventListener('click', () => $('block-list').append(blockRow({ label: '', start: '', end: '', days: [] })));

$('settings').addEventListener('submit', async (event) => {
  event.preventDefault();
  const blocks = [...$('block-list').children].map((row) => ({
    label: row.querySelector('input.label').value.trim(),
    start: row.querySelector('input.start').value,
    end: row.querySelector('input.end').value,
    days: [...row.querySelectorAll('.weekdays input:checked')].map((box) => Number(box.value)),
  }));
  const { mode, tracking, trackingRequired } = $('settings').elements;
  const answer = await call('/cedule/api/settings', {
    line: state.line, mode: mode.value, blocks, tracking: tracking.checked, tracking_required: tracking.checked && trackingRequired.checked,
  });
  if (!answer.ok) {
    toast(errorText(answer.error));
    return;
  }
  toast(t.settingsSaved);
  await load();
});

function confirmRemoval(asking) {
  $('remove-person').hidden = asking;
  $('remove-person-confirm').hidden = !asking;
}

async function setAdmitted(admitted) {
  const answer = await call('/cedule/api/person', { ...forPerson(), line: state.line, admitted });
  if (!answer.ok) toast(errorText(answer.error));
  else toast(admitted ? t.admitted : t.personRemoved);
  await load();
}

$('admit').addEventListener('click', () => setAdmitted(true));
$('remove-person').addEventListener('click', () => confirmRemoval(true));
$('remove-person-no').addEventListener('click', () => confirmRemoval(false));
$('remove-person-yes').addEventListener('click', () => setAdmitted(false));

/* ---- import into the built-in calendar ---- */

let importing = null; // what was checked: { url } or { ics }

function forgetImport() {
  importing = null;
  $('import-result').hidden = true;
  $('import-problem').hidden = true;
}

function importProblem(code) {
  $('import-problem').textContent = errorText(code);
  $('import-problem').hidden = false;
}

async function sendImport(preview) {
  const buttons = $('import').querySelectorAll('button');
  buttons.forEach((b) => { b.disabled = true; });
  const answer = await call('/cedule/api/import', { line: state.line, preview, ...importing });
  buttons.forEach((b) => { b.disabled = false; });
  if (!answer.ok) importProblem(answer.error);
  return answer;
}

$('import-check').addEventListener('click', async () => {
  forgetImport();
  const file = $('import-file').files[0];
  const url = $('import-url').value.trim();
  if (file && file.size > 5 * 1024 * 1024) {
    importProblem('too_large');
    return;
  }
  if (!file && !url) return;
  importing = file ? { ics: await file.text() } : { url };
  const answer = await sendImport(true);
  if (!answer.ok) return;
  const found = answer.data;
  const lines = [t.importFound(found.events, found.upcoming), t.importPeople(found.respondents.map(shortName).join(', '))];
  if (found.skipped_total) {
    lines.push(t.importSkipped(found.skipped_total, found.skipped.map((s) => `  ${s.title || '—'} (${s.count})`).join('\n')));
  }
  if (found.unknown_zones.length) lines.push(t.importZones(found.unknown_zones.join(', ')));
  if (found.replaced) lines.push(t.importReplaced(found.replaced));
  $('import-summary').textContent = lines.join('\n');
  $('import-run').textContent = t.importRun(found.events);
  $('import-result').hidden = false;
});

$('import-run').addEventListener('click', async () => {
  const answer = await sendImport(false);
  if (!answer.ok) return;
  forgetImport();
  $('import-url').value = '';
  $('import-file').value = '';
  toast(t.imported);
  await load();
});

for (const id of ['import-url', 'import-file']) $(id).addEventListener('input', forgetImport);

/* ---- start ---- */

// A new link opened in the same tab only changes the part after #
window.addEventListener('hashchange', () => { state = null; person = null; view = 'person'; load(); });
// Coming back to the tab shows the calendar as it is now, without undoing anything being typed
document.addEventListener('visibilitychange', () => {
  if (!document.hidden && state && !sheet.open && !$('admin').open && !$('app').hidden) load();
});
// The settings have their own button: the one for hours steps aside
$('admin').addEventListener('toggle', () => { $('add').parentElement.hidden = $('admin').open || view === 'team'; });

if (location.hash.length > 1) load();
else showMessage(EXPIRED);
