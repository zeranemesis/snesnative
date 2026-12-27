# snes-recomp

Jeux Super Nintendo recompilés en code natif x86-64, entièrement en mémoire. Un seul programme d'environ 1,5 Mo,
sans installation : `target/release/snes-recomp.exe`.

English: [README.en.md](README.en.md)

- Double-clic : le lanceur, avec les jaquettes. Choisir le dossier des jeux (`.sfc`, `.smc`, `.zip`, et zip dans un zip) : rien n'est extrait.
- Ou déposer un jeu, un zip ou un dossier sur le programme.
- F1 (ou Échap) : ouvrir et fermer le menu en jeu, le même que dans les autres lanceurs (Sauvegardes, Affichage, Fluidité, Son, Commandes, Codes, Succès, Redémarrer, Quitter le jeu), au clavier, à la manette ou à la souris ; dans le lanceur, F1 ouvre les réglages. F5 / F7 : sauver / charger l'état
  (6 emplacements avec vignettes, à choisir dans le menu). Tab : accéléré. Retour arrière : remonter le temps. F6 : changer de place. F8 : ralenti (x1/2, x1/4, puis normal). F9 : image par image (F8 reprend). F12 : photo de l'écran. F11 : plein écran ou fenêtre ; un jeu s'ouvre toujours en plein écran.
- « Pause hors fenêtre », page Fluidité : le menu s'ouvre quand une autre fenêtre passe devant (actif au départ). La vitesse d'« Avance rapide » (x2, x4, x8) se choisit sur la même page.
- Reprise : en quittant, la partie est gardée ; « Reprendre » la retrouve au même endroit. Cela se coupe page Fluidité, « Reprendre où j'ai quitté ».
- RetroAchievements : page Succès du menu, puis nom et mot de passe (qui n'est pas conservé). Les succès sont pris en mode normal (softcore), car les états et le retour en arrière restent permis. La même page montre les badges.
- Manettes Xbox et autres : gâchettes pour accélérer et remonter le temps, Select + Start pour le menu. Page Commandes : chaque bouton se change, avec tir automatique, et la zone morte du stick se règle.
- Pistolets : la souris vise, clic gauche pour tirer. Super Scope, Justifier (Lethal Enforcers : clic droit pour recharger, clic milieu pour Start)
  et fusil MACS sont branchés d'eux-mêmes selon le jeu ; sinon (Tin Star, par exemple), page Commandes, « Branché sur la console ».
- « Réglages à part pour ce jeu », page Affichage pendant une partie, donne au jeu ses propres réglages.
- L'image est donnée à la carte graphique et suit l'écran quand sa fréquence convient (60, 120 ou 240 Hz ; 50 ou 100 Hz pour les jeux européens). Les touches sont alors lues au dernier moment avant l'affichage. « Image calée sur l'écran », une fois coupé, laisse une minuterie donner le rythme.
- Avec une carte graphique, c'est elle qui calcule les filtres ; sans elle, le processeur s'en charge.
- Pages Affichage et Fluidité : filtre (pixels nets, lissé à la force au choix, télé cathodique plate ou bombée, écran LCD), pixels tous identiques (agrandissement entier), mode 7 plus fin, clignotements et ralentissements supprimés, réponse plus rapide.
  « Sans ralentissements » donne au jeu le temps d'une image de plus entre deux images : l'écran et la musique gardent leur vitesse.
  « Transparences adoucies » garde les demi-teintes que la console perdait dans ses transparences.
- Mods : choisir un jeu, puis « Mods ». L'onglet GameBanana montre images et descriptions, et installe ; l'onglet Installés active, coupe ou efface.
  Correctifs `.ips`, `.bps`, `.ebp`, `.xdelta` et `.zspr`, en `.zip`, `.7z`, `.rar` ou posés à la main dans le dossier du jeu. Ils sont appliqués en mémoire :
  le jeu d'origine n'est jamais modifié, et un jeu modifié a ses propres sauvegardes. Presque tous visent la version USA.
- Codes de triche : page Codes du menu. Taper `7E0DBE05` (Pro Action Replay) ou `C222-D4DD` (Game Genie, avec son tiret),
  puis un nom si on veut ; plusieurs codes ensemble se séparent par `+`. Entrée active ou coupe un code, Suppr l'efface.
  Les codes sont gardés pour chaque jeu, et doivent correspondre à sa version (USA, Europe…). Aucun n'est fourni. Certains n'agissent qu'après « Redémarrer ».
- MSU-1 : `Jeu.msu` et `Jeu-1.pcm`, `Jeu-2.pcm`… à côté du jeu.
- Certains jeux ont besoin du programme de leur puce (`dsp1b.bin`, `cx4.bin`, `st010.bin`, `st018.bin`…), dans le dossier des jeux ou dans un zip.

Le programme n'est pas signé : un antivirus peut le bloquer au premier lancement.

Seul dossier écrit : `%APPDATA%\snes-recomp` (réglages, sauvegardes, états, mods, jaquettes, captures). Si le programme s'arrête tout seul, `plantage.txt` y dit où.
Internet sert aux mods (gamebanana.com), aux jaquettes (github.com, coupées par la page Général des réglages) et aux succès, une fois un compte donné (retroachievements.org).
Les archives `.7z` et `.rar` passent par un fichier temporaire, effacé aussitôt, et par le programme `tar` de Windows.

## Linux

Le même programme : décompresser `snes-recomp-linux-x64.tar.gz`, puis lancer `./snes-recomp`. Pour le compiler soi-même, `./livraison-linux.sh` (Rust suffit) fait cette archive dans `dist`.
Il faut un PC 64 bits et SDL2, présent sur presque toutes les distributions (Debian et Ubuntu : `sudo apt install libsdl2-2.0-0`).
En plus, selon l'usage : libcurl pour les succès, jaquettes et mods, `bsdtar` pour les mods en 7z ou rar (`libarchive-tools`), libwebp pour certaines images.
Là où ces pages disent `%APPDATA%\snes-recomp`, c'est `~/.local/share/snes-recomp`.

## Comment

| Fichier | Rôle |
|---|---|
| `machine.rs` | plan mémoire, horloge, registres, DMA ; `explore` traduit le jeu avant qu'il commence |
| `jit.rs`, `asm.rs` | code natif en mémoire et liens entre blocs ; assembleur x64 |
| `cpu.rs`, `spc.rs` | traducteurs du 65816 et du SPC700 |
| `sa1.rs`, `gsu.rs`, `cx4.rs`, `nec.rs`, `arm.rs`, `special.rs` | SA-1, SuperFX, CX4, DSP-1 à 4 / ST010 / ST011, ST018, S-DD1, SPC7110, OBC1, horloges |
| `board.rs` | cartouches de concours, copies protégées, fichiers sans en-tête |
| `ppu.rs`, `dsp.rs` | image et son de la console |
| `mods.rs`, `web.rs`, `shop.rs` | correctifs appliqués en mémoire, GameBanana, page des mods |
| `ra.rs`, `net.rs`, `art.rs` | succès RetroAchievements, serveur, jaquettes et badges |
| `screen.rs`, `filter.hlsl`, `late.rs`, `audio.rs` | image par Direct3D et filtres de la carte graphique ; moment où les touches sont lues ; son à délai court |
| `png.rs`, `crash.rs`, `lang.rs` | photos, rapport de plantage, français et anglais |
| `menu.rs`, `font.rs` | menu en jeu et réglages, les mêmes fichiers que dans nes-recomp, segamark3native et mk-1601native ; au style de Decompii |
| `pause.rs` | les lignes de ce menu propres à cette console |
| `state.rs`, `filter.rs`, `ui.rs`, `win.rs`, `zip.rs`, `msu.rs` | états, filtres, menus, fenêtre, archives, MSU-1 |

Aucune instruction d'un jeu n'est interprétée. Ce qui n'est pas visible à l'avance (code copié en RAM, sauts calculés) est traduit
à sa première exécution. Les boucles qui ne font qu'attendre sont reconnues et
sautées d'un coup jusqu'au prochain événement, sans changer l'image. L'image est dessinée par d'autres cœurs du
processeur pendant que le jeu continue, sans retard ajouté. L'image, le son et les transferts sont des circuits, pas des programmes : ils sont réécrits en Rust.

## Construire et vérifier

    cargo build --release
    cargo test --release
    python tests/essai.py target/release/snes-recomp.exe
    python tests/collection.py <dossier des jeux> <dossier du rapport>

Non géré : Super Game Boy, Satellaview (BS-X), modem XBAND, second pistolet Justifier, lecteur de CD des jeux Emit, correctifs xdelta à double compression, mods qui sont des jeux entiers.

## Licence

GPL-3.0 ou ultérieure : [LICENSE](LICENSE). Travaux repris ou suivis, avec leurs propres licences : [LICENCES.txt](LICENCES.txt).
