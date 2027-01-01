ACR Mods Manager
================

Lets several custom stage mods for Assetto Corsa Rally show up in the game at the same time.

Without it, when two stage mods are installed, only one of them appears in the stage menu: each mod ships its
own copy of the game's stage list, and the game reads only one copy. ACR Mods Manager reads every mod's list and
writes one merged list on top of them. Other mods' files are never modified.

Source code, releases and issues: https://github.com/MathieuVn/ACR-Mods-Manager


INSTALL
-------

Run ACR-Mods-Manager-<version>-setup.exe. No administrator rights are needed (installed for the current user
by default).

The installer is not code-signed, so Windows SmartScreen may show "Windows protected your PC":
click "More info", then "Run anyway".

A few antivirus engines that rely on machine-learning heuristics may flag the installer, because it is new,
unsigned, and the app can download its own updates. The full source code is public on GitHub and every release
is built there from that source.


USE
---

1. Close the game (its files are locked while it runs).
2. Start ACR Mods Manager. The game folder is found through Steam; click "Change..." if it is not.
3. Every installed stage is listed under its rally: click a rally to show its stages. Uncheck a stage (or a
   rally) to hide it from the game menu (its files stay on disk).
4. To install new mods, drop their .zip files on the window, or click "Install from zip...".
5. Click "Install / rebuild registry".

Click "Install / rebuild registry" again after adding or removing mods, after changing checkboxes, and after
every game update.

"Delete" removes a stage's files from disk (the dialog lists everything that goes with it).

When a stage is installed again under the same rally and stage name, the app asks whether the new copy replaces
the old one ("Replace" deletes the old files) or both are kept.


UPDATES
-------

The app checks GitHub for a newer version at startup. It can be turned off in the gear menu. When an update
is available, the installed version can download and run the new installer in one click.


UNINSTALL
---------

Windows Settings > Apps > ACR Mods Manager > Uninstall.

The merged list stays in the game folder. To remove it too, delete the files whose names start with
"pakchunk99-zzzzAcrModsManager" in the game's Paks\~mods folder.


LIMITS
------

- Made for Assetto Corsa Rally 0.7. If a game update changes the stage list format, the app stops with a
  "table layout changed" error instead of writing a broken file. Check GitHub for a new version.
- Changes a mod makes to the game's own stages (as opposed to stages it adds) are not carried over.


LICENSE
-------

MIT License. See the LICENSE file in the installation folder.
