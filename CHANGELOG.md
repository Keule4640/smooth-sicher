# Changes

What is under a version here becomes the text of its release, and what the program shows before it updates. So it is written for
those who use Smooth: what they will notice, in plain words.

Up to 0.5.0 these are the notes of the original, [fursonek/smooth](https://github.com/fursonek/smooth). What came with 0.6.0 to 0.8.3 of this
modified version is listed in the [README](README.md).

## 0.11.0

Eine große Runde Fehlersuche: über hundert Korrekturen an Smooth, Smooth Player und Smooth Task Manager.

### Neu

- Eigene Termine werden jetzt auch in der Pille angekündigt.
- Smooth verbindet sich mit WLAN, das nur WPA3 annimmt. WLAN-Passwörter lassen sich aus einem Passwort-Manager einfügen.
- Smooth sagt Bescheid, wenn Strg+Umschalt+Esc noch eine veraltete Kopie des Task-Managers öffnet, und wie du sie erneuerst.

### Smooth

- Ein Absturz ist behoben, der beim Abspielen von Musik oder Videos auftreten konnte.
- Alt+Tab führt zuverlässig zum zuletzt benutzten Fenster, auch wenn ein anderes Fenster immer im Vordergrund liegt, vom Desktop aus und bei zweimal
  kurz hintereinander.
- Nach einem Fenster mit Administratorrechten bleibt keine Taste mehr hängen, und die Windows-Taste öffnet das Startmenü nicht mehr ungefragt.
- Menüs auf einem zweiten Bildschirm gehen nicht gleich wieder zu. Danach kannst du sofort weitertippen.
- Leiser stellen schaltet einen stummen PC nicht mehr laut. Lautstärke und Musik-Animation laufen nach einem Wechsel des Ausgabegeräts weiter.
- „heute“, „so“ und „12:30 am Samstag“ werden in der Schnelleingabe richtig verstanden.
- Viele Kalender werden genauer gelesen: Wiederholungen, Umlaute und sehr große Dateien.
- Erledigte Aufgaben verschwinden am nächsten Tag auch ohne Neustart.
- Eine beschädigte Sicherung setzt nicht mehr alle Einstellungen zurück.
- Auf kleinen Bildschirmen bleibt alles lesbar, und abgeschnittene Texte auf Deutsch, Englisch und Polnisch sind behoben.
- Die Windows-Taskleiste kommt auch zurück, wenn der Explorer gerade nicht läuft. Entfernen räumt sauberer auf.

### Smooth Player

- Hochkantvideos vom Handy werden richtig herum gespeichert, und Videos aus MKV behalten ihre Bilder pro Sekunde.
- Bei VP9- und AV1-Videos lässt sich jetzt auch der Anfang wegschneiden. Bei VP9 mit 10 Bit (HDR) geht das noch nicht, dann sagt der Player es.
- Filme direkt auf einem USB-Stick stehen nicht mehr doppelt in der Liste und finden ihre Untertitel.
- „Zuletzt gespielt“ vergisst nichts mehr, nur weil ein Laufwerk fehlt.
- Kaputte Untertitel halten den Film nicht mehr auf, und Abbrechen beim Speichern geht viel schneller.

### Smooth Task Manager

- Beendet wird nur noch, was du auch in der Liste siehst. Eine Auswahl springt nicht mehr auf einen anderen Prozess.
- Der Explorer lässt sich wieder starten, wenn er beendet wurde.
- Der gewählte Graph bleibt bei seinem Gerät, und der Anteil der Grafikkarte stimmt auch nach einem Seitenwechsel.

## 0.10.1

### Besser

- Füllt ein Video oder ein nicht erkanntes Spiel den ganzen Bildschirm, hält Smooth nicht mehr alle paar Sekunden kurz an, um die Spieleliste von
  Windows zu lesen. Gelesen wird sie nur noch, wenn sich etwas geändert hat.
- Smooth fragt nicht mehr ständig nach, ob das Mikrofon stumm ist. Windows sagt jetzt Bescheid.
- An vielen Stellen, an denen unerwartete Daten von Windows Smooth hätten beenden können, läuft es nun weiter.
- Scheitert ein Update, bleibt immer ein Programm übrig, das startet.

### Neu

Wenn etwas nicht klappt, sagt Smooth es dir jetzt:

- wenn ein kopiertes Bild nicht gespeichert werden kann,
- wenn Smooth Player oder der Task-Manager nicht aktualisiert werden konnten,
- wenn die Windows-Taskleiste nicht abgesichert ist und nach einem Absturz versteckt bleiben könnte,
- wenn Smooth Player Verlauf und Einstellungen nicht speichern kann,
- wenn beim Entfernen von Smooth Einstellungen liegen geblieben sind.

## 0.10.0

### Neu

- Smooth Task Manager ist dabei. Er steckt in derselben Datei wie Smooth und wird mit installiert, genau wie Smooth Player. Du findest ihn im Startmenü und unter Einstellungen → Info. Beim Öffnen fragt Windows nach Administratorrechten.
- Er zeigt Prozesse, Leistung mit Grafikkarten, App-Verlauf, Autostart, Benutzer, Details und Dienste. Du kannst Prozesse beenden, Autostart-Programme
  ausschalten, Dienste starten und stoppen, neue Tasks ausführen, Prioritäten setzen und Programme in den Effizienzmodus schicken.
- Auf Wunsch öffnet er sich überall statt des Task-Managers von Windows, auch mit Strg+Umschalt+Esc. Schalte das unter Einstellungen → Info ein. Dort
  schaltest du es auch wieder aus.

### Gut zu wissen

- Du hast 0.9.0 oder älter? Installiere diese Version einmal von Hand: smooth.exe herunterladen und mit --install starten. Sie ist mit einem neuen
  Schlüssel signiert, deshalb bietet 0.9.0 sie nicht selbst an. Danach gehen Updates wieder per Klick. Deine Einstellungen bleiben.
- Die Texte im Task-Manager gibt es bisher nur auf Deutsch.
- Entfernst du ihn unter Installierte Apps, öffnet sich wieder der Task-Manager von Windows.

## 0.9.0

### Neu

- Updates per Klick: Gibt es eine neue Version, sagt dir die Pille Bescheid. Ein Klick zeigt, was neu ist, und mit „Jetzt aktualisieren“ wird sie
  geladen, geprüft und gestartet. Von allein wird nichts installiert.
- Startet eine neue Version nicht, kommt die alte von selbst zurück.
- Du willst nicht, dass Smooth nach neuen Versionen sucht? Schalte es unter Einstellungen → Info aus.
- Smooth Player ist jetzt dabei. Er steckt in derselben Datei wie Smooth, du musst nichts extra herunterladen. Du findest ihn im Startmenü und unter
  Einstellungen → Info.
- App-Symbole erscheinen in deiner Akzentfarbe. Wenn du lieber die normalen Farben hast, schalte es unter Einstellungen → Aussehen aus.

### Besser

- Smooth Player: Schmale leere Ränder im Vollbild verschwinden von selbst. Das Bild wird dafür ein kleines Stück größer.
- Smooth Player: Hat ein Film eine ganz andere Form als dein Bildschirm, zum Beispiel ein Kinofilm, bleiben zuerst Ränder, damit nichts fehlt. Mit dem
  Knopf „Bild füllt das Fenster“ oder der Taste Z füllst du sie, dann wird am Rand etwas abgeschnitten. Smooth Player merkt sich deine Wahl.

## 0.5.0

### New

- Icons of programs in the background can be pinned to the bar. Choose "Pin icons" in quick settings, or go to Settings → Bar → Tray
  icons.
- With a bar on every screen, each can show only the apps that have a window there. It is "Open apps" under Settings → Bar.
- Panels can float beside the bar, so nothing on it moves when they open. Turn on "Floating panels" under Settings → Bar.
- The preview of a player has buttons for previous, pause and next, and they reach that player and no other.
- The volume of each app is one click away: the arrow next to the volume in quick settings.
- The size of the app icons on the bar can be chosen, from 16 to 32 pixels.
- A middle click can close an app instead of opening a new window. There is a switch for it under Settings → Bar.
- The disk island can show how busy the disk is instead of the free space.
- The accent can be the one of Windows. That also follows programs with moving wallpapers when they set it.
- The brightness of a screen that shows HDR can be changed.

### Better

- Search finds files on all disks when Windows is set to index them.
- New programs show up in Start within seconds, and uninstalled ones leave it.
- A click on a notification opens what it is about when the program says where that is.
- The bar steps aside for more games, not only those from Steam.
- Another tab or another page of the settings changes only what is new, and the rest no longer blinks. Changing a colour or a size no
  longer takes you back to the top of the page.
- Icons in the notification area are sharp.
- A picture of the wallpaper stands in for the glass on Windows 10, and the icons there are no longer empty boxes. Smooth is still made
  for Windows 11.

### Fixed

- SourceTree and other programs that show their progress on the taskbar no longer crash at their start.
- Menus of icons in the background stay open, and the bar no longer covers their last entries.
- Pinned profiles of Chrome and Brave have their own icon, open, and keep their windows to themselves.
- The bar comes back over maximized windows that draw their own title bar.
- Programs that dim the screen or draw on it no longer make the bar go away.
- Alt+Tab goes to the previous window even when the pointer lies over another one.
- Turning off the bar on other screens no longer crashes Smooth when the settings are open on one of them.
- A laptop beside a bigger screen has its brightness back, and a screen that cannot be dimmed no longer dims another one.
- Events made in other time zones show at the right time. Events on weekdays stay away from the weekend, and those that give their length
  have one.
- "timer 1.5h" runs for an hour and a half, not for fifteen hours.
- A screenshot flies into the pill once, not twice.
- The preview of a colour stays in sight while you pick it.

Most of this was made by people who joined in since the last version. Thank you @yanexx01, @W4L0KI, @marotherwise, @ardakrt, @till-tus,
@AetherLapse, @usopp-sama, @VitorAf0nso, @desmonub, @juminai, @MihCWats, @samu-el, @Kukzze, @yrCodem, @uqruu8, @arex6240,
@Jnyananjan, @dlndaii, @n3vzery, @electr0x0 and everyone who wrote down what went wrong!

## 0.4.1

### Fixed

- Maximized windows end where the bar begins. The space for the bar was not kept before, so it covered their edge.
- Pinned programs like Steam and Proton VPN have their icon back, and open with a click.
- Icons of programs in the background stay in the list. Some of them, Proton VPN for one, were gone after a moment.
- Windows of programs that run as administrator come back when you click them on the bar.
- Pins keep the order they have on the Windows taskbar, also when some of the programs are open already.
- Smooth no longer closes right after its start on some versions of Windows when there are a few notifications.
- The bar no longer waits for the Windows taskbar to answer. That could make it hang, most of all on older versions of Windows 11.
- Events that repeat every month show all their dates, and "the second Tuesday" or "the last working day" are understood.

### Better

- Win+B goes to the icons of programs in the background. The arrow keys move between them, and Shift+F10 or the menu key opens their
  menu.

Most of this comes from people who found the cause or sent the fix. Thank you @sakazux, @sh-ayu, @pyrosensei, @pabloescobar-reborn,
@sivasaiboggu and @MortezaFp!

## 0.4.0

### New

- Win+V opens what you copied: texts, links, colours, files, and pictures large enough to see. Type to search, and Enter puts it
  right where you were typing. What you need often can be kept for good.
- A screenshot flies into the pill and waits there for a few seconds. Drag it into a chat or a folder, or point at it for a closer
  look and draw on it. It goes away by itself and stays in the list. If you would rather not see it, there is a switch under
  *Settings → Notifications*.
- Everything in the list can be dragged out into any program.

### Better

- The bar no longer comes out over a game or a video in full screen when the pointer gets to the edge of the screen.

## 0.3.1

### Better

- A program started from Start, from search or from the bar has the keyboard at once. Before, you often had to click into it first,
  most of all with browsers.

## 0.3.0

### New

- The menu of an app in Start and in search opens the location of its file, and uninstalls it after a question. Apps from the Store
  also have a way to their settings there.
- The menu of an app on the bar opens the location of its file too.

### Better

- Menus over a panel are frosted, so that the text under them no longer shines through.

## 0.2.0

The first version to download, and the first that can replace itself with the next one.

### New

- Smooth looks for new versions. The pill says when there is one, a click shows what is new, and one more click brings it. If the
  new version does not start, the old one takes its place again.
- Windows can be moved by dragging their preview out of the bar, also to another screen.
- The agents of T3 Code can speak up in the pill when they need an answer. It is off until you switch it on under Notifications.
- Apps found by searching can be pinned to Start.

### Better

- Alt+Tab lays windows out wider than tall, so two or three of them are next to each other.
- A bar that hides comes back faster, and spreads out from where the pointer is.
- AI limits take less room: small rings on the bar, everything else after a click.
