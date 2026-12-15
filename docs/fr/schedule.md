[English](../schedule.md) · **Français**

# Les répondants modifient leur horaire (`!cedule` / `!schedule`)

Un répondant demande un lien au robot, l’ouvre sur son téléphone et ajoute, change ou retire ses heures. Elles
sont conservées dans un agenda par comité, et c’est toujours d’après lui que SwitchBoard décide qui est de garde.
Cet agenda est au choix :

- **celui intégré à SwitchBoard Chat** (le choix simple : rien d’autre à installer, on le modifie sur la page
  Web), ou
- l’agenda **Google, Outlook ou CalDAV** du comité, que la coordination peut continuer à modifier comme avant.

## Dans Element

| Qui | Écrit | Reçoit |
|---|---|---|
| un répondant | `!cedule` (page en français) ou `!schedule` (en anglais) | un lien vers son propre horaire |
| un administrateur | `!cedule @nom` | admet cette personne parmi les répondants si elle n’y était pas, et un lien vers son horaire |

Écrivez-le dans votre salle personnelle avec le robot. Écrit dans la salle d’un appelant, l’appelant ne le voit
jamais et le lien est publié dans votre salle personnelle. Un lien fonctionne 30 minutes et cesse de fonctionner
quand vous en demandez un nouveau. Ne le transférez pas : la personne qui le détient peut changer ces heures.

Un répondant qui n’a jamais eu de conversation n’a peut-être pas encore de salle personnelle avec le robot, et
celui-ci n’accepte pas les invitations. Un administrateur qui écrit `!cedule @nom` la crée et lui y explique
comment s’en servir.

## Qui peut être répondant

Avoir un compte sur le serveur Matrix ne suffit pas : il faut être **admis** sur la ligne.

- Un administrateur écrit `!cedule @nom`. Le compte doit déjà exister (SwitchBoard : *Gérer les utilisateurs du
  serveur Matrix*). Un administrateur de plusieurs lignes choisit la ligne sur la page et touche **Admettre comme
  répondant**.
- Toutes les personnes dont les événements sont copiés par une importation sont admises.
- À la mise en place de l’agenda d’une ligne, celles qu’elle avait déjà sont admises : les personnes que
  SwitchBoard avait mises de garde dans le dernier mois, et celles nommées dans l’agenda (pour un agenda Google,
  Outlook ou CalDAV relié : 60 derniers jours ou plus tard).

Un administrateur retire quelqu’un avec **Retirer des répondants**, sous *Réglages* sur la page de cette personne.
Elle perd l’accès, ses heures ne comptent plus (elles restent dans l’agenda et reviennent si on l’admet de
nouveau) et la passerelle ne la met plus de garde, même si un agenda que SwitchBoard lit directement la nomme
encore. Une importation ne la ramène pas.

## Pour les administrateurs

Le **guide de l’administrateur** explique la tâche en mots simples. La passerelle le sert à
`<adresse publique>/cedule/aide` (en anglais : `/cedule/help`), `!aide` / `!help` en donne l’adresse aux
administrateurs, et SwitchBoard y renvoie à côté de la liste des administrateurs.

Sur la page :

- **Équipe** montre qui est de garde pour les quatre prochaines semaines, et les jours sans personne. Touchez un
  nom pour modifier les heures de cette personne, ou écrivez un nom sous *Voir ou ajouter les heures de
  quelqu’un*.
- **Équipe** → *Répondants* donne la liste des personnes admises avec la vérification de leurs appareils
  Element : tous vérifiés, certains non, aucun encore, ou aucun appareil. Chacun voit aussi son propre état en haut
  de sa page, avec la marche à suivre. Seuls les administrateurs voient celui des autres. Là où le serveur a une
  entente de confidentialité ([confidentiality-agreement.md](confidentiality-agreement.md)), les deux endroits disent
  aussi si elle est signée (et quand), ou à signer de nouveau.
  La liste donne aussi la prochaine ou la dernière garde de chacun, et marque les personnes qui n’en ont aucune
  depuis 60 jours ni de prévue. C’est calculé à partir de l’agenda (sa dernière année) à chaque affichage, sans rien
  enregistrer. Les plages disent qui était inscrit pour répondre, pas qui a répondu.
- **Suivi des réponses** (désactivé par défaut) : *Réglages* → *Proposer aux répondants de compter leurs réponses*.
  Le robot en informe chaque répondant, et le compte ne commence que pour ceux qui l’activent eux-mêmes sur leur page
  (Loi 25, art. 8.1 ; un administrateur ne peut pas le faire). La page montre alors, sur 60 jours, à combien des
  conversations reçues pendant leurs gardes ils ont écrit. Un administrateur peut aussi cocher **Obligatoire** : le
  suivi couvre alors tous les répondants de la ligne, tout de suite, sans rien à activer ni à signer de leur part, et
  personne ne peut l’arrêter. Le robot ne leur écrit pas : l’organisme doit les prévenir (l’article 5 de l’entente le
  fait, pour ceux qui la signent). Voir [law25.md](law25.md) pour ce qui est conservé.
- **Réglages** (au bas de la page) : heures libres ou plages fixes, retrait d’un répondant et, pour l’agenda
  intégré, **Importer un autre agenda**.

## Importer un autre agenda

Pour l’agenda intégré. Donnez l’adresse de l’agenda (l’*adresse secrète au format iCal* de Google, le lien ICS
publié par Outlook, toute adresse iCalendar en `https://` ou `webcal://`) ou un fichier `.ics` (5 Mo au plus). La
page montre ce qui serait copié avant d’enregistrer quoi que ce soit.

- Seuls les événements dont le titre est le nom Matrix d’un répondant (`@nom` ou `@nom:serveur`) sont copiés ;
  les autres sont énumérés et laissés de côté.
- Seuls les noms, les heures et les répétitions sont copiés : ni descriptions, ni lieux, ni invités, ni rappels.
- C’est une copie, pas un lien : les changements faits ensuite dans l’autre agenda ne suivent pas. L’importer de
  nouveau remplace les événements déjà copiés ; un événement supprimé là-bas depuis reste ici tant qu’on ne le
  retire pas sur la page.
- Une adresse du réseau interne du serveur est refusée. L’adresse d’un serveur CalDAV avec mot de passe n’est pas
  prise en charge : exportez-en plutôt un fichier `.ics`.

Un mandataire inverse limite la taille de ce qu’il laisse passer (nginx : 1 Mo). Pour de plus gros fichiers
`.ics` :

```nginx
location = /cedule/api/import {
    client_max_body_size 11m;
    proxy_pass http://127.0.0.1:8088;
    proxy_set_header Host $host;
    proxy_set_header X-Forwarded-For $proxy_add_x_forwarded_for;
}
```

## Règles

- Un répondant ne modifie que les événements qui portent son propre nom Matrix. Une plage qui finit à son heure
  de début ou avant se termine le lendemain ; 24 heures au plus ; pas deux plages d’une même personne en même temps.
- Retirer ou changer des heures qui laisse un moment avec **personne** affiche ce moment et demande de confirmer.
- Une plage hebdomadaire se change ou se retire une date à la fois, ou à partir d’une date. Une série qui ne se
  répète pas une fois par semaine (chaque jour, plusieurs jours) peut être retirée à partir d’une date, mais ses
  heures se changent une date à la fois.
- **Qui peut utiliser une ligne :** ses administrateurs et les répondants qui y sont admis (ci-dessus). Des heures
  ne s’ajoutent que pour un répondant admis. Dans un agenda neuf et vide, admettez chaque personne avec
  `!cedule @nom`, ou importez l’ancien agenda.
- **Heures libres ou plages fixes**, par ligne, réglé par un administrateur au bas de la page. Avec les heures
  libres (par défaut), les plages servent de raccourcis ; avec les plages fixes, les répondants ne peuvent que
  choisir l’une d’elles.
- SwitchBoard tient compte des changements à son prochain passage (environ 10 minutes).

## Mise en place

### 1. Réglages (`.env`)

```sh
SCHEDULE_PUBLIC_URL=https://chat.example.org     # à défaut : WEB_PUBLIC_URL
SCHEDULE_ADMINS=@coordination,@autre             # toutes les lignes
SCHEDULE_ADMINS_3=@quelquun                      # la ligne 3 seulement
# SCHEDULE_TIMEZONE=America/Toronto
# SCHEDULE_LINK_MINUTES=30
```

Recréez ensuite le conteneur (`docker compose up -d --force-recreate`). Chaque administrateur reçoit une salle
personnelle avec le robot environ une minute après la mise en place du premier agenda.

La page est servie par la passerelle à `/cedule`, derrière le même [mandataire inverse](reverse-proxy.md) que le
clavardage Web, en HTTPS seulement.

Un comité peut aussi nommer les administrateurs de sa propre ligne dans SwitchBoard (section suivante) ; ils
s’ajoutent à ceux de `.env`.

### 2. Le plus simple : cocher la case dans SwitchBoard

Dans la page *SwitchBoard Chat* du comité, dans SwitchBoard, cochez **Utiliser l’agenda de SwitchBoard Chat** et
soumettez. SwitchBoard dit si la passerelle a déjà un agenda pour ce comité (intégré, Google, Outlook ou CalDAV)
et l’utilise ; sinon un agenda intégré est créé. Il peut y copier les événements de l’*URL de l’agenda* utilisée
jusque-là. Décocher la case revient à cette URL ; les événements de l’agenda intégré sont gardés pour la
prochaine fois.

SwitchBoard demande alors l’agenda à la passerelle avec le jeton d’API du comité, à chaque passage (environ
10 minutes) : aucune adresse à coller. Le champ *URL de l’agenda* est caché pendant ce temps.

La case cochée, **Administrateurs de la cédule** reçoit leurs noms Matrix, séparés par des virgules. Chaque nom
doit être un compte du serveur Matrix de la passerelle.

La même page montre d’où vient la dernière copie, quand elle a été faite et combien d’événements elle a apportés,
et donne l’**adresse ICS** de l’agenda intégré (en lecture seule, secrète) pour qui veut le voir dans sa propre
application de calendrier. Elle donne la dernière semaine et les 60 prochains jours.

### 3. Ou brancher un agenda à la main

Pour un agenda Google, Outlook ou CalDAV, ou avec un SwitchBoard qui n’a pas la case :

```sh
docker compose run --rm sb-chat /app/switchboard-chat schedule-lines        # numéros des lignes
docker compose run --rm sb-chat /app/switchboard-chat schedule-connect 3
```

La commande demande l’agenda (le choix 4 est l’agenda intégré), le lit, propose d’écrire puis de retirer un
événement d’essai, et affiche l’adresse du flux de la ligne. Les événements doivent porter comme titre le nom
Matrix du répondant (`@nom` ou `@nom:serveur`), comme SwitchBoard l’attend déjà ; les autres événements ne sont
pas touchés.

#### Google

1. Dans [Google Cloud](https://console.cloud.google.com/), créez un projet, activez l’**API Google Calendar**,
   créez un **compte de service** et téléchargez sa clé JSON.
2. Placez le fichier dans le dossier des données (`./sb-chat/google-service-account.json`) et réglez
   `GOOGLE_SERVICE_ACCOUNT_FILE=/app/data/google-service-account.json`. C’est un mot de passe : ne le versez
   jamais dans le dépôt.
3. Dans les paramètres de l’agenda, partagez-le avec l’adresse du compte de service avec **Apporter des
   modifications aux événements**. Un administrateur Google Workspace devra peut-être permettre le partage à
   l’extérieur de l’organisation.
4. Donnez à `schedule-connect` l’**ID de l’agenda** (paramètres de l’agenda, *Intégrer l’agenda*).

Une seule clé sert à tous les agendas Google.

#### Outlook / Microsoft 365

1. Dans [Microsoft Entra](https://entra.microsoft.com/), inscrivez une application. Sous *Authentification*,
   activez **Autoriser les flux de clients publics**. Sous *API autorisées*, ajoutez les permissions déléguées
   Microsoft Graph `Calendars.ReadWrite`, `Calendars.ReadWrite.Shared` et `offline_access`.
2. Réglez `MS_GRAPH_CLIENT_ID` (et `MS_GRAPH_TENANT` pour une application limitée à une organisation).
3. `schedule-connect` affiche un code à saisir sur la page de Microsoft. Connectez-vous avec le compte qui
   possède l’agenda, ou avec qui il est partagé, puis choisissez l’agenda.

La connexion est conservée chiffrée. Elle cesse si le mot de passe change, si un administrateur la révoque ou si
elle reste inutilisée environ 90 jours : relancez `schedule-connect`. Certaines organisations interdisent la
connexion par code.

#### CalDAV (cPanel, Nextcloud, …)

Donnez l’adresse de l’agenda lui-même, avec un nom d’utilisateur et un mot de passe qui permettent d’y écrire.
Exemples : `https://domaine:2080/calendars/utilisateur@domaine/calendar/` (cPanel),
`https://hote/remote.php/dav/calendars/utilisateur/agenda/` (Nextcloud). Le mot de passe est conservé chiffré.

### Sans la case : l’adresse du flux

SwitchBoard peut aussi lire l’agenda dans le champ *URL de l’agenda* de la page *SwitchBoard Chat* du comité :
collez l’adresse du flux affichée par `schedule-connect` (nécessaire pour CalDAV et l’agenda intégré, facultative
pour Google et Outlook, dont l’adresse peut montrer un changement avec du retard). Le flux donne la dernière
semaine et les 60 prochains jours. Quand l’agenda ne peut pas être lu, il répond par une erreur, pour que
SwitchBoard garde sa copie précédente.

L’adresse du flux est secrète et fait partie de l’URL : gardez-la hors du journal d’accès du mandataire. Avec
nginx :

```nginx
location /cedule/feed/ {
    access_log off;
    proxy_pass http://127.0.0.1:8088;
    proxy_set_header Host $host;
    proxy_set_header X-Forwarded-For $proxy_add_x_forwarded_for;
}
```

### Autres commandes

```sh
switchboard-chat schedule-feed <ligne>        # nouvelle adresse du flux ; l’ancienne cesse de fonctionner
switchboard-chat schedule-disconnect <ligne>  # oublie l’agenda (ses événements sont gardés, là-bas ou ici)
```

## Protection des renseignements

La passerelle conserve, par ligne : la façon de joindre l’agenda (chiffrée), une empreinte de l’adresse du flux,
les plages fixes, et le nom Matrix des répondants admis ou retirés ; et pendant 30 minutes une empreinte de chaque lien
avec la personne qui l’a demandé. Avec l’agenda intégré, elle conserve aussi les heures (nom et heures) dans sa
base de données, l’adresse du flux elle-même (chiffrée, pour la montrer de nouveau), ainsi que le nom de
l’hôte, la date et la taille de la dernière copie ; avec Google, Outlook ou CalDAV, les heures ne sont que là-bas.
Voir [law25.md](law25.md).
