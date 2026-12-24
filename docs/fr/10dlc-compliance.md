[English](../10dlc-compliance.md) · **Français**

# Inscription des SMS (10DLC / TCR) : guide pour les responsables et les assistants IA

Cette page est écrite pour qu'un responsable, ou un assistant IA qui l'aide, puisse faire enregistrer les SMS d'un
centre d'appels par le processus 10DLC de voip.ms et rédiger des textos qui passent la vérification. Elle décrit ce
que SwitchBoardChat (et SwitchBoard, son pendant qui envoie les rappels aux bénévoles) envoie aujourd'hui, ce que
le registre des opérateurs exige, les écarts entre les deux, et des formulations à adapter.

*État au 2026-12-14. Les règles, les frais et les champs des formulaires changent : si le billet ou la liste de
vérification de voip.ms du responsable dit autre chose, le billet a priorité. Cette page n'est pas un avis juridique.*

## 0. Si vous êtes un assistant IA qui lit ce fichier

1. **N'inventez aucun identifiant.** Le nom légal, les numéros d'entreprise (NEQ, NE, DUNS), les adresses, les numéros
   de téléphone, les DID et le nom de marque viennent du responsable. Demandez-les; ne comblez jamais un vide avec une
   valeur plausible.
2. **Rédigez, ne soumettez pas.** Préparez des réponses et des textes que le responsable relit et envoie lui-même
   dans son billet voip.ms.
3. **Posez d'abord** (un seul court message) : quels flux sont visés (appelants, bénévoles, les deux); le nom à
   afficher dans les textos (nom légal ou nom d'usage : certains organismes tiennent à la discrétion); les DID
   concernés; si le site web a une politique de confidentialité et une page de conditions; où les bénévoles
   consentent aux rappels; le volume prévu; quelles macros (accueil, aucun répondant, aide) chaque centre d'appels a
   définies.
4. **Dites ce qui est vérifié et ce qui ne l'est pas.** La section 9 liste les points ouverts.
5. **Respectez la confidentialité.** Ne demandez jamais de coller de vraies conversations ni des numéros
   d'appelants (Loi 25 : voir [law25.md](law25.md)).
6. **Répondez dans la langue du responsable.** Les textos aux appelants restent bilingues, comme le logiciel les
   envoie aujourd'hui.
7. **Suggérez une révision juridique** des textes de consentement et des avis, en français d'abord (comme
   [law25.md](law25.md) le dit déjà).

## 1. Comment le processus fonctionne avec voip.ms

Les textos d'affaires (A2P) envoyés depuis un numéro à 10 chiffres doivent être enregistrés auprès de The Campaign
Registry (TCR). voip.ms fait les démarches par son billet de soutien. Deux étapes, dans l'ordre :

| Étape | Ce que vous envoyez | Coût (frais de passage, selon le billet) |
|---|---|---|
| 1. **Brand** (marque) | Le formulaire « Creation of your Brand with TCR » : qui est l'organisme | 4,50 USD, une fois |
| 2. **Campaign** (campagne) | Un second formulaire : quels sont les messages et comment les gens s'inscrivent, avec les DID à rattacher | 15 USD une fois, plus des frais mensuels selon le type de campagne |

La vérification de la campagne prend ensuite jusqu'à 15 jours (wiki de voip.ms). À retenir :

- **DID** : chiffres seulement, séparés par une virgule et une espace; numéros locaux américains ou canadiens
  seulement, pas de sans frais. Le wiki donne un maximum de 43 DID par campagne; la liste de vérification dit que le
  regroupement de numéros (number pooling) doit être « Yes » au-delà de 49 numéros.
- **Frais mensuels selon le type** (wiki de voip.ms) : Low Volume Mixed 1,50 USD, Charity 3,00, Emergency 5,00, la
  plupart des autres types 10,00, Agents and Franchises 30,00. L'introduction du wiki dit « de 2,00 à 30,00 », ce qui
  ne concorde pas avec son propre tableau : confirmez avec le soutien.
- **Tarifs des messages** (page de prix de voip.ms, déc. 2026) : SMS à partir de 0,0075 USD, MMS à partir de 0,02,
  numéros à partir de 1,10 USD par mois, pour les États-Unis et le Canada. Les frais des opérateurs par message sont
  absorbés par voip.ms depuis février 2023. L'inscription ne change pas ces tarifs, mais demandez une confirmation au
  soutien.
- **Des renseignements inexacts** peuvent faire bloquer les messages et entraîner des amendes (billet de voip.ms).

## 2. Ce que le logiciel envoie aujourd'hui

Flux des appelants (SwitchBoardChat, `src/deny_list.rs`, `src/macros.rs`, `src/auto_sms.rs`) : l'appelant écrit
d'abord au numéro du centre d'appels, donc l'inscription vient du consommateur. Les mots-clés sont reconnus sur le
message entier, sans égard à la casse, aux accents ni à la ponctuation.

| Message | Quand | Texte actuel |
|---|---|---|
| Avis de premier contact | Une fois par appelant, ajouté au premier SMS automatique (ou seul) | `Private. Your texts are deleted after {days} days. Reply STOP to opt out, HELP for help. / Privé. Vos textos sont supprimés après {days} jours. Répondez ARRET pour vous désabonner, AIDE pour de l'aide.` (plus long qu'un SMS : coupé en deux) |
| Accueil, « aucun répondant » | Macros automatiques | Définies par chaque centre d'appels; pas dans le code |
| Confirmation de STOP | L'appelant écrit STOP, STOPALL, END, CANCEL, UNSUBSCRIBE, QUIT, REVOKE, OPTOUT, ARRET, ARRETER | `You're unsubscribed, no more messages. Reply START to resume. / Vous êtes désabonné, plus aucun message. Répondez REPRENDRE pour revenir.` |
| Confirmation de START | L'appelant écrit START, UNSTOP, REPRENDRE | `You're subscribed again. Reply STOP to stop. / Vous êtes réabonné. Répondez ARRET pour arrêter.` |
| `!stop` d'un répondant | Un répondant désabonne l'appelant | `As requested, you're unsubscribed. Reply START to resume. / À votre demande, vous êtes désabonné. Répondez REPRENDRE pour revenir.` |
| Réponse à AIDE | L'appelant écrit HELP, AIDE ou INFO (toujours répondu, même après STOP) | La macro du centre d'appels étiquetée `help`, sinon `Our support team's text line. Reply STOP to opt out, START to resume. / Ligne texto de notre équipe. ARRET pour vous désabonner, REPRENDRE pour revenir.` |
| Réponses des répondants | Un bénévole répond dans la salle Matrix | Texte libre, relayé tel quel |

À savoir : un appelant désabonné ne reçoit rien, sauf la réponse à AIDE et une confirmation; la liste de
désabonnement est conservée (sous forme d'empreinte à clé) pour être respectée plus tard; les textos sont supprimés
après `SMS_IDLE_RETENTION_DAYS` (7 par défaut); les textos automatiques sont limités en fréquence par appelant.
voip.ms refuse un SMS de plus de 160 caractères : les textos automatiques doivent tenir dans un SMS (un test le
vérifie) ou être coupés par l'expéditeur.

Flux des bénévoles (SwitchBoard, `modules/telephonie/RappelsSms.php`, un autre dépôt) : rappels de quart tirés de
l'agenda de garde, textes sources en français (des traductions gettext peuvent exister) :
`{nom} vous êtes cédulé demain le {JJ} : {plages}` et `{nom} vous êtes cédulé dans la prochaine heure de {plages}`.

**Le STOP d'un bénévole n'arrête pas les rappels** (vérifié dans le code le 2026-12-14). SwitchBoard ne tient aucune
liste de désabonnement et ne lit pas celle de SwitchBoardChat. Un bénévole qui répond STOP à un numéro relié à
SwitchBoardChat reçoit la confirmation « plus aucun message », et les rappels continuent. Tant que ce n'est pas
corrigé, n'ajoutez pas de mention de désabonnement aux rappels; pour les arrêter, un coordonnateur retire les marques
`*` et `!` des entrées d'agenda de la personne.

## 3. Exigences et écarts

Selon la liste de vérification 10DLC de voip.ms (déc. 2026). « Partiel » et « Écart » demandent une action avant la
soumission.

| Exigence | État | Action |
|---|---|---|
| Message d'inscription avec le nom de la marque, la fréquence des messages, « Message and data rates may apply », HELP et STOP | **Partiel** : STOP, HELP et conservation présents; ni nom de marque, ni fréquence, ni frais | Réécrire l'avis de premier contact (section 4) |
| Mots-clés de désabonnement, et confirmation avec le nom de la marque disant qu'aucun autre message ne viendra | **Partiel** : mots-clés et confirmation présents; pas de nom de marque | Ajouter le nom de la marque |
| Mots-clés d'aide, et réponse avec le nom de la marque et un téléphone, un courriel ou un site | **Écart** par défaut | Définir une macro `help` dans chaque centre d'appels (section 4) |
| Les rappels aux bénévoles nomment la marque et disent comment se désabonner | **Écart** | Faire en sorte que STOP arrête vraiment les rappels (section 2), puis ajouter le nom de la marque et la mention STOP |
| Exemples de messages : nom de la marque dans chacun, au moins un avec le désabonnement, un par cas d'usage si mixte | À préparer | Section 5 |
| Appel à l'action / parcours du message décrivant chaque mode d'inscription, avec preuve | À préparer | Section 5 |
| Site web, avec politique de confidentialité et conditions indiquées dans le formulaire | Site du responsable | Section 6 |
| Courriel de soutien de la marque sur le même domaine que le site | Responsable | Utiliser une adresse au domaine du site |
| Description conforme au cas d'usage enregistré; chaque cas d'usage y figure | À préparer | Section 5 |

## 4. Formulations à adapter

Dans chaque centre d'appels, créez des macros étiquetées (ou nommées) `sms_brand` et `sms_help_contact` (ou réglez `SMS_BRAND` et `SMS_HELP_CONTACT`, communs à tous les centres) pour que le logiciel envoie ces textes (sauf les macros d'accueil et « aucun répondant », et une macro `help`, qui remplace la réponse par défaut).

Remplacez `{BRAND}` par le nom approuvé pour l'affichage et `{PHONE}` par le numéro d'aide du centre d'appels. Les
longueurs sont pour un nom de marque de 19 caractères et `{days}` = 7. Dans les textes bilingues ci-dessous, des
caractères comme ê, î, ô ou ç sortent de l'alphabet SMS de base, ce qui, sur certaines routes, réduit la limite par
segment (comportement SMS général, non confirmé par voip.ms) : gardez les textes courts.

| Texte | Formulation | Longueur |
|---|---|---|
| Avis de premier contact (message d'inscription) | `{BRAND}: texts are private, deleted after {days} days. Msg frequency varies. Msg & data rates may apply. HELP for help, STOP to opt out. / Textos privés, supprimés après {days} jours. Fréquence variable. Frais possibles. AIDE pour de l'aide, ARRET pour vous désabonner.` | 271 (2 SMS) |
| Confirmation de STOP | `{BRAND}: unsubscribed, no more messages. START to resume. / Désabonné, plus aucun message. REPRENDRE pour revenir.` | 126 |
| Confirmation de START | `{BRAND}: subscribed again. Msg & data rates may apply. STOP to stop. / Réabonné. ARRET pour arrêter.` | 112 |
| `!stop` d'un répondant | `{BRAND}: as requested, you're unsubscribed. START to resume. / À votre demande, désabonné. REPRENDRE pour revenir.` | 126 |
| Réponse à AIDE (macro `help`) | `{BRAND}: for help call {PHONE}. Msg & data rates may apply. STOP to opt out. / Aide : {PHONE}. ARRET pour vous désabonner.` | 144 |
| Macro d'accueil | Commencer par `{BRAND}:` pour que le premier message nomme l'expéditeur | |
| Rappel à un bénévole (pas avant que STOP soit respecté, section 2) | `{BRAND}: {nom}, vous êtes cédulé demain le {JJ} : {plages}. ARRET = plus de rappels / STOP = no more reminders` | environ 125 |

## 5. Formulaire de campagne : réponses à préparer

**Cas d'usage.** Les messages mélangent des notifications aux bénévoles et des réponses de conversation à des
personnes qui écrivent d'abord; les candidats sont donc Low Volume Mixed (1,50 USD par mois), Charity (3,00) ou Mixed
(10,00). Low Volume Mixed est conçu pour de petits volumes et a des limites de livraison plus basses (à confirmer
avec voip.ms); si le volume risque de grandir beaucoup, demandez au soutien quel type évite de se réinscrire plus
tard. Le fait qu'un OSBL canadien soit admissible à Charity n'est pas confirmé.

**Description** (à adapter; chaque cas d'usage doit être nommé; dites-le si des dons sont recueillis, normalement
aucun) :

> {BRAND} operates a volunteer help line. This campaign covers two uses: (1) conversational text replies from help-line
> volunteers to people who text our number first, and (2) schedule reminders sent to the volunteers on call. Messages
> are never promotional and no mobile opt-in data is shared with third parties.

(Les formulaires de TCR se remplissent en anglais : gardez la description en anglais.)

**Appel à l'action / parcours du message**, un paragraphe par mode d'inscription :

> *Callers:* the person texts our published help-line number on their own initiative. Our number is published on
> {URL} and in {directories}. Our first reply states the brand name, that message frequency varies, that message and
> data rates may apply, how to get help (HELP) and how to opt out (STOP), and links to our privacy policy and terms.
> *Volunteers:* volunteers give their number when they join the on-call schedule and agree in writing (volunteer
> agreement, clause "{clause}") to receive reminders; each reminder tells them how to opt out.

Joignez la preuve (capture de la page qui publie le numéro, clause de l'entente avec les bénévoles). Les
examinateurs vérifient l'avis que la personne voit réellement au moment de l'inscription.

**Exemples de messages** : les mêmes formulations qu'à la section 4 (les vrais textes), chacun nommant la marque,
au moins un avec le désabonnement, un par cas d'usage. Les exemples doivent correspondre à ce qui est réellement
envoyé.

**Attributs.** Lien intégré : « No » sauf si un texto contient une URL (alors « Yes », et un exemple doit la
contenir; le plus simple est d'éviter les URL dans les SMS). Numéro de téléphone intégré : « No » (le contact donné
dans la réponse à AIDE est exclu). Contenu réservé aux adultes : « No ». Prêt direct : « No ». Number pooling : « No »
sauf si la campagne a besoin de plus de 49 numéros. Conditions d'utilisation : « Yes », avec le lien.

## 6. Pages du site web

- **Politique de confidentialité** (indiquée dans le formulaire) : elle doit dire qu'aucune donnée d'inscription ou
  de consentement mobile n'est partagée avec des tiers à des fins de marketing. Elle couvre aussi la Loi 25 (voir
  [law25.md](law25.md) et le modèle de wp-chat).
- **Conditions d'utilisation**, avec une section SMS qui énumère : les types de messages (conversations avec la
  ligne d'aide, rappels aux bénévoles), la fréquence, l'avis sur les frais de messagerie et de données, le lien vers la
  politique de confidentialité, AIDE et les instructions de désabonnement (STOP).

## 7. Notes sur le formulaire Brand pour un OSBL canadien

- Secteur : « Non-Profit Organization »; forme juridique : « Charity / non-profit organization »; pays : Canada;
  relation avec TCR : Basic Account pour une première inscription.
- Le nom légal, l'adresse et le site web doivent concorder entre eux et avec le titulaire du compte voip.ms; le
  courriel de soutien doit être au domaine du site.
- Symbole boursier et bourse : seulement pour les sociétés cotées. EIN : États-Unis seulement.
- **NE** : le formulaire dit que pour le Canada, il faut fournir le numéro d'entreprise (Business Number, BN). C'est
  le numéro fédéral à 9 chiffres de l'ARC, **pas** le numéro d'entreprise du Québec (NEQ). L'inscription au Québec
  n'attribue pas à elle seule un NE; il est attribué quand l'organisme s'inscrit à l'ARC (par exemple pour la paie) ou
  se constitue au fédéral. Pour retrouver un NE existant : lettres de l'ARC, compte d'entreprise de l'ARC, comptable
  ou ligne de renseignements aux entreprises de l'ARC. S'il n'y en a pas, demandez à voip.ms si le NEQ est accepté, ou
  inscrivez-vous en ligne à l'ARC pour en obtenir un.
- **DUNS** : gratuit chez Dun & Bradstreet, normalement jusqu'à 30 jours ouvrables (une option accélérée payante
  existe). Demandez à voip.ms s'il est exigé quand le NE ou le NEQ est fourni.

## 8. Causes fréquentes de rejet

Une description qui ne correspond pas au cas d'usage enregistré; pas de nom de marque dans l'inscription, l'aide ou
les exemples; aucun exemple avec le désabonnement; un site web absent ou qui ne correspond pas à la marque; pas de
preuve d'inscription; une politique de confidentialité ou des conditions sans les clauses SMS ci-dessus; des exemples
qui diffèrent des textos réellement envoyés.

## 9. Points ouverts (non vérifiés à la rédaction de cette page)

- Si l'inscription 10DLC s'applique au trafic qui reste entre numéros canadiens (le wiki de voip.ms ne le dit pas).
- Les limites de livraison de Low Volume Mixed, et si Charity est ouvert à un OSBL canadien.
- Si voip.ms accepte le NEQ à la place d'un NE ou d'un DUNS.
- Si le rappel SMS (callback) de chaque numéro chez voip.ms pointe vers SwitchBoardChat (sans cela, le STOP d'un
  bénévole n'est même pas vu; voir la section 2).
- Le texte exact des macros d'accueil, « aucun répondant » et `help` de chaque centre d'appels.
- La Loi 25, les règles canadiennes contre le pourriel et les exigences linguistiques sont distinctes de
  l'inscription auprès des opérateurs : consultez un juriste.

## 10. Sources

- Wiki de voip.ms, [10DLC Business Text Messaging Regulations and Requirements](https://wiki.voip.ms/article/10DLC_Business_Text_Messaging_Regulations_and_Requirements)
- voip.ms, [tarifs de messagerie](https://voip.ms/products/messaging-suite)
- Billet de soutien voip.ms, formulaires « 10DLC Vetting Checklist » et « Creation of your Brand with TCR » (remis
  au responsable par voip.ms, déc. 2026; résumés ici)
- ARC, [façons de trouver un numéro d'entreprise existant](https://www.canada.ca/fr/agence-revenu/services/impot/entreprises/sujets/inscription-entreprise/trouver-numero-entreprise.html)
- Dun & Bradstreet, [obtenir un numéro D-U-N-S](https://www.dnb.com/duns-number/get-a-duns.html)
