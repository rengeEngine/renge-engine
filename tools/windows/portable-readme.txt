RENGE ENGINE - PORTABLE WINDOWS VERSION

Extract the whole folder, then open renge-engine.exe. Nothing is installed.
Keep the files in this folder together. Settings are kept for your Windows
account in %APPDATA%\renge and %LOCALAPPDATA%\renge.

Windows may say it doesn't recognize the app, because it isn't signed.

Places are saved as .renge files and models as .rengem. Files from earlier
versions still open. Saving one makes a new .renge file beside it and leaves
the old file alone. Settings from earlier versions are carried over.


THINGS TO TRY

  - View > Color Scheme: Kanagawa Wave, Gruvbox and many more.
  - examples\materials.renge shows every built-in material. Pick one for a
    part with Home > Material.
  - examples\shaders.renge shows what shaders can do. Add one to a part with
    Model > Shader.
  - Every game has text chat. Voice chat is off until a script turns it on:
      game:GetService("VoiceChatService").Enabled = true
    Then each player presses the microphone button at the bottom left. It
    starts off in every game. Use headphones.
  - The guides folder explains movement, animations, chat, shaders,
    materials and exporting. The files open in Notepad.


EDITING TOGETHER OVER STEAM

Both of you need:
  - this same version of Renge Engine
  - Steam running and signed in, each with your own account
  - to be friends on Steam

Person 1:
  1. Open or make a place.
  2. Open the Steam menu and choose Edit Together.
  3. Copy the lobby number and send it to your friend.

Person 2:
  1. Open Renge Engine, then the Steam menu.
  2. Paste the number under "Join a friend" and press Join.

The first time, use the number rather than a Steam invite: Steam only knows
this program is open after it has joined or opened something.

Steam shows you as playing "Spacewar". That is Valve's test app, which Renge
Engine uses until a game has an app ID of its own.

TEAM TEST

While you are editing together:
  1. One of you presses "Team Test" in the Steam window. The game opens
     in its own window, on that person's computer.
  2. The other presses "Join Team Test" in their Steam window.
You are now in the same game. You can go on editing while it runs. It ends
when the person who started it closes the game.


Good to know:
  - Each of you saves your own copy of the place.
  - The last change to a property wins. A script counts as one property, so
    don't both type in the same script at once.
  - Both of you can minimise the windows: the session goes on.
  - "Host Play" in the same window lets friends join and play the place.


IF IT CRASHES

Open the editor again: it offers what you hadn't saved. Then:
  - Send the newest text file in %LOCALAPPDATA%\renge\crash to whoever gave
    you this program. It says what went wrong.
  - Try another setting for Graphics API in the settings (Renge Engine page):
    Vulkan or DirectX 12. Updating the graphics driver often helps too.


LICENSE

Renge Engine is a modified version of rustudio. Both are free software under
the GNU General Public License, version 3 (GPL-3.0-only):
https://www.gnu.org/licenses/gpl-3.0.html
Whoever gives you this program must also offer you its source code. It comes
with no warranty. steam_api64.dll is Valve's, and so is
phonon.dll (STEAM-AUDIO-LICENSE.txt).
