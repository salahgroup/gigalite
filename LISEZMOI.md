<div align="center">

<img src="packaging/icone.png" width="96" alt="Icône de GigaLite">

# GigaLite

**Un explorateur et éditeur SQLite natif, qui reste rapide sur des bases de plusieurs Go.**

[![Compilation](https://github.com/salahgroup/gigalite/actions/workflows/compiler.yml/badge.svg)](https://github.com/salahgroup/gigalite/actions/workflows/compiler.yml)
[![Licence : MIT](https://img.shields.io/badge/licence-MIT-16a34a)](LICENSE)
[![Dernière version](https://img.shields.io/github/v/release/salahgroup/gigalite?color=2563eb)](https://github.com/salahgroup/gigalite/releases/latest)
![Rust 1.95+](https://img.shields.io/badge/rust-1.95%2B-b7410e)
![SQLite 3.54.1](https://img.shields.io/badge/SQLite-3.54.1-0f80cc)
![Windows, Linux, macOS](https://img.shields.io/badge/plateformes-Windows%20%7C%20Linux%20%7C%20macOS-475569)

[English](README.md) · Français

</div>

![Une table filtrée, avec l'éditeur de cellule JSON ouvert](docs/images/data-fr.png)

GigaLite ouvre, parcourt, modifie, interroge et analyse des bases SQLite. Il reprend les fonctions de DB Browser for SQLite et ajoute des outils pour les gros fichiers. Une table de 32 millions de lignes (2,8 Go) est à l'écran en moins d'une demi-seconde, avec 17 Mo de mémoire.

C'est un seul exécutable de 25 Mo, écrit en Rust. Il n'embarque pas de navigateur, ne demande rien à installer et se passe de carte graphique. L'interface existe en français et en anglais.

GigaLite est un projet indépendant, sans lien avec DB Browser for SQLite ni avec le projet SQLite.

## Sommaire

- [Fonctions](#fonctions)
- [Captures d'écran](#captures-décran)
- [Installation](#installation)
- [Prise en main](#prise-en-main)
- [Quand les modifications sont écrites](#quand-les-modifications-sont-écrites)
- [Filtres de colonne](#filtres-de-colonne)
- [Raccourcis clavier](#raccourcis-clavier)
- [Ligne de commande](#ligne-de-commande)
- [Performances](#performances)
- [Sécurité et vie privée](#sécurité-et-vie-privée)
- [Réglages](#réglages)
- [Limites connues](#limites-connues)
- [Compiler](#compiler)
- [Tests](#tests)
- [Architecture](#architecture)
- [Contribuer](#contribuer)
- [Logiciels tiers](#logiciels-tiers)
- [Licence](#licence)

## Fonctions

### Parcourir et modifier les données

- Filtrer chaque colonne (`>10`, `10~20`, `/regex/`, `NULL`…), chercher dans toutes les colonnes ou écrire une condition SQL libre.
- Trier sur plusieurs colonnes.
- Modifier dans la grille, dans un formulaire, ou à travers une vue qui a des déclencheurs `INSTEAD OF`.
- Copier et coller des plages avec Excel ou LibreOffice.
- Rechercher, remplacer, et annuler les cellules modifiées une par une.
- Figer ou masquer des colonnes, afficher les valeurs avec un format de date ou une expression SQL, colorer les cellules selon des règles.
- Suivre les clés étrangères avec Ctrl+clic.
- Voir et modifier une cellule en texte, JSON, XML, hexadécimal ou image, charger ou enregistrer son contenu dans un fichier.

### Concevoir la structure

- Créer et modifier des tables, index, vues et déclencheurs. L'éditeur de table indique si un changement est immédiat ou recopie la table.
- Dessiner automatiquement le diagramme des relations et l'exporter en SVG ou PNG.
- Régler les pragmas dans un onglet dédié.

### Écrire du SQL

- Plusieurs onglets, coloration, complétion, mise en forme, historique et paramètres.
- Recherche et remplacement, avec expressions régulières.
- Plan d'exécution commenté.
- Résultats de plusieurs millions de lignes, exportables sans relancer la requête.

### Importer et exporter

| | CSV | JSON | JSON Lines | SQL | Excel | Markdown | HTML |
|---|:-:|:-:|:-:|:-:|:-:|:-:|:-:|
| Import | ✓ | ✓ | ✓ | ✓ | | | |
| Export | ✓ | ✓ | ✓ | ✓ | ✓ | ✓ | ✓ |

- L'import CSV détecte le séparateur, l'encodage et le type des colonnes, et montre un aperçu.
- Données, résultats, scripts, structure et diagramme s'impriment. L'aperçu s'ouvre dans le navigateur, d'où l'on peut aussi enregistrer un PDF.

### Analyser

- **Espace disque** pris par chaque table et chaque index.
- **Profil de colonne** : valeurs distinctes, nombre de `NULL`, étendue, moyenne, répartition, valeurs les plus fréquentes.
- **Recherche globale** d'un texte dans toutes les tables.
- **Comparaison de deux bases**, qui écrit le script SQL transformant l'une en l'autre.
- **Graphiques** (courbe, points, barres) à partir d'une table ou d'un résultat, enregistrés en PNG ou SVG.

### Et aussi

- **Chiffrement** : ouvrir, créer et changer la clé de bases SQLCipher, ou faire une copie chiffrée ou en clair.
- **Projets** (`.glproj`) : garder requêtes, bases attachées, filtres, tris, disposition des colonnes et graphiques. Les projets de DB Browser (`.sqbpro`) s'ouvrent aussi.
- Bases attachées, extensions, copie de sauvegarde à chaud, contrôles d'intégrité, `VACUUM`, `ANALYZE`.
- Palette de commandes (Ctrl+P), thèmes sombre et clair, choix des polices et des couleurs du SQL.

## Captures d'écran

| Éditeur SQL | Diagramme des relations |
|---|---|
| ![Éditeur SQL et ses résultats](docs/images/sql-fr.png) | ![Diagramme de cinq tables liées](docs/images/diagram-fr.png) |
| **Profil de colonne** | **Thème clair** |
| ![Statistiques et répartition d'une colonne](docs/images/analysis-fr.png) | ![Table de 600 000 lignes en thème clair](docs/images/light-fr.png) |

Les données affichées sont fictives.

## Installation

Les paquets sont sur la page [Releases](../../releases). On peut aussi [compiler le projet](#compiler).

Les changements de chaque version : [CHANGELOG.md](CHANGELOG.md) (en anglais).

| Système | Fichier | État |
|---|---|---|
| Windows 64 bits | `GigaLite.exe` | Plateforme principale, testée sous Windows 11 |
| Windows 64 bits, installation | `GigaLite-installation.exe` | Même programme, s'installe lui-même |
| Linux x86-64 | `gigalite-linux-x86_64.tar.gz` | Testé sous Ubuntu 24.04 dans une machine virtuelle, avec X11 et Wayland |
| macOS 11 ou plus récent, Intel et Apple Silicon | `gigalite-macos.dmg` | Usage de base vérifié sous macOS 15 (Intel) et macOS 26 (Apple Silicon) |

### Windows

**Sans installation** : lancer `GigaLite.exe`.

**Avec installation** : lancer `GigaLite-installation.exe`. Il s'installe dans `%LOCALAPPDATA%\Programs\GigaLite`, sans droits d'administrateur. Il ajoute une entrée au menu Démarrer et un désinstalleur, et peut associer les fichiers `.db`, `.sqlite` et `.glproj`.

Pour installer sans aucune fenêtre :

```powershell
.\GigaLite-installation.exe --installer --silencieux
```

Pour désinstaller :

```powershell
.\GigaLite-installation.exe --desinstaller --silencieux
```

L'exécutable n'est pas signé : Windows peut avertir que l'éditeur est inconnu au premier lancement.

### Linux

```bash
tar -xzf gigalite-linux-x86_64.tar.gz
./gigalite
```

`./gigalite --installer` copie le programme dans `~/.local/bin` et l'ajoute au menu des applications, avec l'association des fichiers. Pour le faire sans fenêtre, ajouter `--silencieux`. Pour le retirer : `~/.local/bin/gigalite --desinstaller --silencieux`.

Il faut :

- glibc 2.30 ou plus récent (Ubuntu 20.04, Debian 11, Fedora 31 et suivants) ;
- un bureau X11 ou Wayland. Le mode `-q` s'en passe ;
- `xdg-desktop-portal` avec le module du bureau, ou `zenity`, pour les boîtes de fichiers. GNOME et KDE les fournissent. Sans l'un ni l'autre, **Ouvrir** ne fait rien : donner le fichier en ligne de commande.

Les tests ont tourné dans une machine virtuelle QEMU, avec les gestionnaires de fenêtres Openbox et Weston. Les vrais bureaux GNOME et KDE, et un PC Linux physique, n'ont pas encore été essayés.

### macOS

Ouvrir `gigalite-macos.dmg` et copier GigaLite dans le dossier Applications. Le même fichier marche sur les Mac Intel et Apple Silicon. Quand cette page ou l'application indique `Ctrl`, appuyer sur `⌘`.

L'application n'est pas notariée par Apple : macOS la bloque la première fois. Essayer de l'ouvrir une fois, puis aller dans **Réglages Système > Confidentialité et sécurité** et choisir **Ouvrir quand même**.

À chaque compilation, GitHub ouvre le paquet sur les deux types de Mac, lance une requête et enregistre la base. Les boîtes de fichiers, l'impression et un usage quotidien n'ont pas encore été essayés. [Racontez-nous](#contribuer) ce qui se passe.

## Prise en main

1. Lancer GigaLite et appuyer sur **Ctrl+O**, ou déposer une base dans la fenêtre.
2. Choisir une table dans l'onglet **Données**. Écrire dans les cases sous les en-têtes pour filtrer, cliquer un en-tête pour trier.
3. Appuyer sur **Entrée** ou **F2** pour modifier une cellule.
4. Ouvrir l'onglet **SQL**, écrire une requête et appuyer sur **F5**.
5. Appuyer sur **Ctrl+S** pour écrire les modifications dans le fichier.

**Ctrl+P** ouvre la palette de commandes, qui mène à toutes les tables et commandes.

## Quand les modifications sont écrites

Rien n'est écrit dans la base avant **Enregistrer** (Ctrl+S). **Annuler les modifications** revient au dernier enregistrement.

Quatre actions font exception et agissent tout de suite :

- un changement dans l'onglet **Pragmas** ;
- `VACUUM` ;
- un changement de clé de chiffrement ;
- un script SQL qui contient `COMMIT`.

## Filtres de colonne

| Écrire | Pour garder les lignes dont la valeur |
|---|---|
| `abc` | contient « abc » |
| `=abc` `<>abc` | est égale à « abc », en est différente |
| `>10` `<=5` | se compare à un nombre ou à un texte |
| `10~20` | est entre 10 et 20 inclus |
| `a%b_` | suit un motif `LIKE` |
| `/motif/` | suit une expression régulière |
| `NULL` `NOT NULL` | est vide, est renseignée |

## Raccourcis clavier

| Partout | |
|---|---|
| Ctrl+O | Ouvrir une base |
| Ctrl+S | Enregistrer les modifications |
| Ctrl+P | Palette de commandes |
| Ctrl+1 … Ctrl+6 | Changer d'onglet |

| Données | |
|---|---|
| Entrée, F2 | Modifier la cellule |
| Suppr | Mettre la sélection à `NULL` |
| Ctrl+C, Ctrl+Maj+C | Copier, copier avec les en-têtes |
| Ctrl+V | Coller des cellules |
| Ctrl+A | Tout sélectionner |
| Ctrl+Z | Annuler la dernière cellule modifiée |
| Ctrl+Début, Ctrl+Fin | Première ligne, dernière ligne |
| Ctrl+clic sur une valeur | Suivre la clé étrangère |
| Maj+clic sur un en-tête | Trier sur une colonne de plus |
| F5 | Relire la table |

| SQL | |
|---|---|
| F5, Ctrl+Entrée | Tout exécuter, ou la sélection |
| Maj+F5 | Exécuter l'instruction du curseur |
| Ctrl+Espace | Compléter |
| Ctrl+/ | Commenter les lignes |
| Ctrl+F, Ctrl+H | Rechercher, remplacer |
| F3, Maj+F3 | Résultat suivant, précédent |
| Ctrl+T | Nouvel onglet |

## Ligne de commande

```text
gigalite [options] [base | projet | fichier CSV]

  -s, --sql <fichier>      Exécuter ce script après l'ouverture
  --import-csv <fichier>   Importer ce fichier CSV
  -t, --table <table>      Table à afficher, ou destination de l'import
  -q, --quit               Tout faire sans fenêtre, enregistrer, puis quitter
  -R, --read-only          Ouvrir en lecture seule
  -S, --settings <fichier> Utiliser ce fichier de réglages
  -v, --version            Afficher la version
  -h, --help               Afficher cette aide
```

Ouvrir une base sur une table précise, en lecture seule :

```bash
gigalite -R -t clients boutique.db
```

Importer un CSV puis exécuter un script, sans fenêtre :

```bash
gigalite -q --import-csv clients.csv -t clients -s nettoyage.sql boutique.db
```

Avec `-q` :

- la base est créée si elle n'existe pas ;
- les CSV sont importés avant les scripts, quel que soit l'ordre des options ;
- le code de sortie est 0 en cas de succès, 1 en cas d'erreur ;
- les bases chiffrées ne sont pas prises en charge, car aucune option ne permet de donner la clé.

Sous Windows, PowerShell n'attend pas la fin d'un programme à fenêtre. Dans un script, envoyer la sortie dans un tube pour attendre : `.\GigaLite.exe -q -s nettoyage.sql boutique.db | Out-Host`.

## Performances

GigaLite a été chronométré face à six logiciels sur 39 épreuves, les 26 et 27 décembre 2026. Sa médiane était la meilleure sur les 39. En voici une sélection ; plus c'est bas, mieux c'est.

| Épreuve | GigaLite | DB Browser 3.13.1 | Letos 4.0.4 | HeidiSQL 12.23 | DBeaver 26.3.1 | DbGate 7.4.0 | Beekeeper 6.3.7 |
|---|--:|--:|--:|--:|--:|--:|--:|
| Lancement | **187 ms** | 560 ms | 418 ms | 781 ms | 5,4 s | 3,0 s | 2,4 s |
| Lancer et voir une table de 32 M de lignes (2,8 Go) | **451 ms** | 5,4 s | 2,2 s | 4,6 s | 7,8 s | 5,4 s | 3,1 s |
| Mémoire avec cette table ouverte | **17,3 Mo** | 382 Mo | 50,3 Mo | 21,9 Mo | 366 Mo | 361 Mo | 941 Mo |
| Page suivante | **12 ms** | 19 ms | 17 ms | 22 ms | 42 ms | 22 ms | 170 ms |
| Chercher un texte dans 32 M de lignes, sans index | **619 ms** | 5,9 s | 4,6 s | 5,5 s | 5,7 s | 5,3 s | 5,1 s |
| Jointure et regroupement, 5 M de lignes | **2,1 s** | 9,2 s | 7,8 s | 14,5 s | 7,9 s | 4,4 s | 4,1 s |
| Modifier 4 M de lignes | **2,1 s** | 5,2 s | 2,8 s | 3,3 s | 3,3 s | 2,8 s | 2,6 s |
| Exporter 5 M de lignes en CSV | **0,56 s** | 13,2 s | 12,2 s | 33,4 s | 10,3 s | 23,9 s | 156 s |
| Importer 2 M de lignes CSV | **1,2 s** | 2,4 s | 31,8 s | 66 s | 7,1 s | 88 s | version payante |

**À lire avant de citer ces chiffres.**

- Les épreuves ont été choisies et programmées par l'auteur de GigaLite, sur un seul PC : Ryzen 5 8645HS, 32 Go de RAM, SSD NVMe, Windows 11.
- Elles ne portent que sur SQLite. HeidiSQL, DBeaver, DbGate et Beekeeper Studio gèrent aussi MySQL, PostgreSQL et d'autres, ce que GigaLite ne fait pas. Une partie de leur poids vient de là.
- GigaLite a été optimisé sur ces mêmes épreuves, après un premier passage qui montrait où il perdait. Les autres n'ont pas eu cette chance.
- Les autres logiciels sont en version gratuite, avec leurs réglages d'origine.
- Les fichiers étaient déjà en mémoire cache de Windows. Une base plus grande que la mémoire libre dépend surtout du disque.
- L'écart le plus serré est de 1,1 fois : la mémoire avec 3 000 tables, face à HeidiSQL.

Les valeurs brutes sont dans [`benchmark/mesures-comparatif.json`](benchmark/mesures-comparatif.json). Les scripts sont dans [`benchmark/outils`](benchmark/outils). La variable `GIGALITE_BENCH` indique le dossier des bases de test et des autres logiciels.

Pour chronométrer le moteur sur votre machine, le second argument étant le nombre de lignes à fabriquer :

```bash
cargo run --release --example mesure -- grosse.db 5000000
```

## Sécurité et vie privée

**Vie privée.** GigaLite ne collecte rien et n'envoie rien. La seule requête réseau qu'il fait est la recherche de mise à jour, et seulement si vous la demandez : depuis le menu **Aide**, ou au démarrage si vous l'activez.

**Bases reçues d'un inconnu**

- Les vues et déclencheurs ne peuvent pas utiliser vos extensions, sauf si vous l'autorisez dans Préférences ▸ Extensions.
- L'import d'un script SQL refuse d'ouvrir un autre fichier ou de changer la clé. L'onglet SQL et l'option `-s` n'ont pas cette limite : relisez un script avant de l'y exécuter.
- Un projet qui pointe vers un autre ordinateur demande votre accord avant de se connecter.
- Pour un CSV destiné à Excel, cochez **Neutraliser les formules** si les données viennent d'un inconnu.

**Clés de chiffrement**

- Les requêtes qui contiennent une clé ne vont pas dans l'historique, et la clé est masquée dans le journal.
- Les clés ne sont pas enregistrées dans les projets. Un projet garde en revanche le texte exact de vos onglets SQL : n'y laissez pas de clé.

**Les extensions** sont du code natif, avec les mêmes droits que GigaLite. Ne chargez que celles de confiance.

**Signaler une faille.** N'ouvrez pas de ticket public. Passez par *Security ▸ Report a vulnerability* sur la page du dépôt.

## Réglages

Les préférences sont dans le menu **Édition** : langue, polices, couleurs du SQL, cache, limite de lignes, extensions, mises à jour.

| Système | Fichier de réglages |
|---|---|
| Windows | `%APPDATA%\GigaLite\reglages.json` |
| Linux, macOS | `~/.config/gigalite/reglages.json` |

| Variable d'environnement | Effet |
|---|---|
| `GIGALITE_CONFIG` | Dossier qui contient le fichier de réglages |
| `GIGALITE_LANG` | `fr` ou `en`, l'emporte sur la préférence |
| `GIGALITE_UPDATE_URL` | Adresse de mise à jour par défaut, lue **à la compilation** |

Par défaut, c'est la page des versions de ce projet. L'adresse de mise à jour doit commencer par `https://`. Ce peut être l'adresse `releases/latest` de l'API GitHub, ou un fichier JSON comme celui-ci :

```json
{"version": "1.1.0", "url": "https://example.com/download"}
```

## Limites connues

- Trier sans index lit toute la table. GigaLite propose alors de créer l'index.
- Une vue triée ou filtrée, ou un résultat SQL, s'arrête à 1 million de lignes par défaut. Cela se change dans les préférences (0 = sans limite).
- Tant que des modifications ne sont pas enregistrées, les lectures partagent la connexion d'écriture et ne sont plus parallèles.
- Ctrl+Z n'annule que les cellules modifiées. Pour le reste, utiliser **Annuler les modifications**.
- Dans une vue, une ligne n'est modifiable que si aucune autre ne lui est identique.
- Excel est limité à 1 048 575 lignes de données par feuille. L'export prévient s'il est tronqué.
- L'impression des données s'arrête aux 5 000 premières lignes.
- Sous macOS, un double-clic sur une base ne l'ouvre pas dans GigaLite. Passer par **Ouvrir**.
- Pas de liaison avec DBHub.io.

## Compiler

Il faut [Rust](https://rustup.rs) 1.95 ou plus récent et un compilateur C (MSVC Build Tools sous Windows, GCC ou Clang sous Linux, Xcode Command Line Tools sous macOS). SQLite et SQLCipher sont compilés avec le projet.

```bash
git clone https://github.com/salahgroup/gigalite.git
cd gigalite
cargo build --release
```

Le programme est `target/release/gigalite` (`gigalite.exe` sous Windows). Une copie dont le nom contient `installation` sert d'installateur.

- **`LNK1104` sous Windows** : le chemin est trop long. Définir `CARGO_TARGET_DIR` vers un dossier court, par exemple `C:\t`.
- **Application et image disque macOS**, sur un Mac : `bash packaging/macos.sh target/release/gigalite sortie`. Le résultat vaut pour le processeur de ce Mac ; le [workflow](.github/workflows/compiler.yml) montre comment compiler pour les deux.
- **Intégration continue** : [`compiler.yml`](.github/workflows/compiler.yml) teste le moteur et compile les trois systèmes à chaque envoi.

## Tests

```bash
cargo test
```

Il y a 99 tests, dont un ignoré par défaut :

| Suite | Tests | Ce qu'elle couvre |
|---|--:|---|
| `--lib` | 33 (32 sous Linux) | Analyse du SQL, filtres, structure, tri, réglages, mises à jour |
| `--test moteur` | 30 | Moteur : lecture, écriture, import, export, chiffrement |
| `--test interface` | 23 | La vraie interface, pilotée par des clics et des touches |
| `--test securite` | 12 | Bases, projets et scripts hostiles |
| `--test anglais` | 1 | Aucun texte français dans l'interface anglaise |

Les suites passent sous Windows 11 et Ubuntu 24.04. Sous Linux, les tests d'interface ont besoin d'un pilote Vulkan ; `mesa-vulkan-drivers` suffit.

Avec `GIGALITE_CAPTURES` réglé sur un dossier existant, les tests d'interface y enregistrent leurs captures d'écran.

## Architecture

```text
src/
  main.rs, cli.rs      Démarrage et ligne de commande
  window.rs            Fenêtre, entrées, rythme des images
  raster.rs            Dessin par le processeur
  crypto.rs            Fonctions cryptographiques pour SQLCipher
  install.rs           Installateur intégré
  update.rs            Recherche de mise à jour
  lang.rs              Traductions anglaises
  db/                  Moteur, sans code d'interface
    engine.rs          Connexions, tâches de fond, transactions
    view.rs            Lecture par pages, parcours parallèles, modification
    psort.rs           Tri parallèle
    spool.rs           Gros résultats gardés sur le disque
    vfs.rs             Accès aux fichiers, lectures et écritures groupées
    io.rs              Import et export
    ddl.rs, schema.rs  Changement et lecture de la structure
    tools.rs, sql.rs   Analyse, comparaison, découpage du SQL
  ui/                  Interface, un fichier par onglet ou panneau
tests/                 Tests d'intégration
examples/              Outils de mesure du moteur
benchmark/             Valeurs brutes et scripts
packaging/             Icônes et paquet macOS
```

Quelques choix expliquent l'essentiel de la vitesse :

- **Une connexion écrit, plusieurs lisent.** Les écritures passent par une seule connexion, dans une transaction ouverte jusqu'à l'enregistrement. Les lectures utilisent un groupe de connexions en lecture seule, et les grands parcours sont partagés entre fils par plages de `rowid`.
- **Seulement ce qui se voit.** La grille charge des pages de lignes autour de l'écran, jamais la table entière.
- **Les gros résultats vont sur le disque.** Un résultat de plusieurs millions de lignes est écrit dans un fichier temporaire, puis relu page par page. Ce fichier est chiffré quand la base l'est.
- **Dessin par le processeur.** [egui](https://github.com/emilk/egui) construit l'interface et un petit moteur ne redessine que les zones qui changent. Cela évite la mémoire et le temps de démarrage d'un pilote graphique.

## Publier une version

Régler la version dans `Cargo.toml` et `Cargo.lock`, ajouter sa section dans `CHANGELOG.md`, pousser sur `main`, puis pousser le tag `vX.Y.Z`. Le [workflow](.github/workflows/compiler.yml) compile pour chaque système, vérifie et crée la release.

## Contribuer

Signalements, idées, traductions et code sont les bienvenus.

**L'aide la plus utile aujourd'hui** : utiliser GigaLite au quotidien sous macOS, ou sur un vrai bureau GNOME ou KDE, et raconter ce qui se passe.

**Pour signaler un bogue**, ouvrir un [ticket](../../issues) avec le résultat de `gigalite --version`, votre système, les étapes pour le reproduire et, si possible, une petite base d'exemple. Ne joignez jamais de données privées.

**Pour proposer un changement**

1. Pour un gros changement, ouvrir d'abord un ticket pour se mettre d'accord.
2. Créer une branche, avec un seul sujet par demande de fusion.
3. Ajouter un test qui échoue sans votre changement.
4. Lancer `cargo test` et vérifier que tout passe.

**Conventions du projet**

- Les textes de l'interface s'écrivent en français avec `tr("…")` ou `trf!`, et leur version anglaise va dans `src/lang.rs`. Le test `anglais` échoue s'il en manque une sur les écrans qu'il visite.
- `src/db` ne dépend jamais d'egui.
- Le code ne porte pas de commentaires : les noms et les tests l'expliquent.
- Un changement qui se dit plus rapide vient avec des mesures avant et après.

## Logiciels tiers

GigaLite repose entre autres sur :

| Logiciel | Rôle | Licence |
|---|---|---|
| [SQLite](https://sqlite.org) | Moteur de base de données | Domaine public |
| [SQLCipher](https://www.zetetic.net/sqlcipher/) | Chiffrement | BSD-3-Clause |
| [rusqlite](https://github.com/rusqlite/rusqlite) | Liaison avec SQLite | MIT |
| [egui](https://github.com/emilk/egui) | Interface | MIT ou Apache-2.0 |
| [winit](https://github.com/rust-windowing/winit) | Fenêtres et entrées | Apache-2.0 |
| [resvg](https://github.com/linebender/resvg) | Rendu SVG | MIT ou Apache-2.0 |
| [RustCrypto](https://github.com/RustCrypto) | AES, HMAC, PBKDF2, SHA | MIT ou Apache-2.0 |

[`THIRD-PARTY-LICENSES.txt`](THIRD-PARTY-LICENSES.txt) contient les textes de licence de tout ce que contient le programme publié. Tout ce que contient le programme publié est utilisable sous une licence permissive. Une dépendance qui ne sert qu'aux tests, `colored`, est sous MPL-2.0. Le dossier [`vendor`](vendor/README.md) contient quatre copies adaptées, pour éviter des paquets visés par une alerte de sécurité.

## Licence

GigaLite est publié sous [licence MIT](LICENSE). Sauf mention contraire de votre part, toute contribution envoyée est sous la même licence.

Les logiciels tiers gardent leur propre licence.
