Cavetto for Linux

Choose the Debian package or the portable archive. Check the downloaded file
against SHA256SUMS from a trusted source before installing. This local build
has no distribution signature. Package checksums detect damage and cannot
establish a publisher's identity.

Debian users
  From the download directory install the .deb with your package manager.
  Open Cavetto in the applications menu. Install a newer .deb the same way.
  Remove the package with your package manager to keep your personal files.

Display and runtime
  Use a 64-bit Linux desktop and a package matching your CPU and system
  libraries. On Debian 13 the desktop uses libxcb1, libx11-6, libxkbcommon0,
  libxkbcommon-x11-0, libwayland-client0, libfontconfig1, libfreetype6,
  libstdc++6, zlib1g, libgcc-s1 and fonts such as fonts-dejavu-core.
  The desktop can draw on the CPU. For GPU rendering install libvulkan1
  and your GPU's Vulkan driver, for example mesa-vulkan-drivers. CPU mode
  supports right-angle rotations and common blur effects. Some transforms
  and large blur effects may be omitted. If graphics startup fails, try
    RUNE_CPU_FIRST=only cavetto
  The automated installation checks use virtual displays. They cannot
  verify your machine's compositor, input devices or graphics hardware.
  Install fonts-noto-cjk for Chinese and zenity for graphical startup errors.
  File import uses a desktop portal with a FileChooser provider. Credentials
  need a working Secret Service.

Local video and sound
  The desktop includes its own decoder and plays local video in the app.
  Sound uses the system's default ALSA output. On Debian 13, install
  libasound2t64. On older Debian releases this library is named libasound2.
  For PipeWire or PulseAudio, enable the matching ALSA plugin provided by
  your distribution. If sound is unavailable, check the desktop output
  device and default ALSA routing, then reopen the video.

  The last sections of this packaged README contain the FFmpeg license,
  instructions for relinking with a modified library and the miniaudio
  license. The Debian package also puts these separate documents in
  /usr/share/doc/cavetto. The per-user installation keeps this README at
  ~/.local/lib/cavetto-desktop/current/README.txt.

Portable archive
  The per-user installer uses Python 3.
  You can also run ./cavetto from the extracted directory directly.

  From the extracted directory, without sudo, run
    ./install

  Then open Cavetto in the applications menu or run
    ~/.local/bin/cavetto

  To update, close Cavetto and run ./install from a new verified download.
  Check the installed build or switch back to the previous desktop with
    ~/.local/bin/cavetto-manage --status
    ~/.local/bin/cavetto-manage --rollback

  If the menu entry, icon or launch command disappears, close Cavetto
  and restore its launchers without changing the active or previous build
    ~/.local/bin/cavetto-manage --repair

  If the manager itself is missing or predates this option, use the
  installer from a verified download that supports repair
    ./install --repair

  Repair checks the installed files and recreates missing shortcuts.
  It stops if another file has replaced a shortcut, if packaged files have
  changed, or if the current build cannot be identified. Keep any custom
  files and investigate the reported conflict before retrying.

  If an update or rollback was interrupted, run --status first. The manager
  uses the active version to finish or undo the switch and restores the
  matching rollback choice. If the version pointers conflict with the
  update record, keep the installation directory intact for diagnosis.
  If the first installation or the copy of a new download was interrupted,
  run ./install from the verified download again. The installer discards
  an identified partial copy. It leaves unrecognized files in place.

  To remove the desktop files without removing your data, run
    ~/.local/bin/cavetto-manage --uninstall

  Keep the same HOME and XDG_DATA_HOME for these commands. The installer
  leaves other programs' files untouched and stops on conflicting paths.
  Desktop rollback changes the executable and its built-in assets only.
  It cannot restore data or undo upgrades made to your profile.

First steps
  From Home, select Reader and choose Add to board. In Board, choose
  Save as, then Documents or Archive. Open Files to see the saved copy.
  Close and reopen Cavetto to check your saved work.
  To read an RSS or Atom file, run cavetto --feed "/path/to/feed.xml".
  To review a local signed application, open Apps and choose Manage packages
  or run cavetto --apps. Verify the publisher key through a separate trusted
  channel before installing. Open an installed app from Apps or run
    cavetto --app APP_ID
  --check verifies the embedded resources without creating your profile.
  --check --app APP_ID instead verifies that user's installed application.

Find an app in a registry running on this computer
  Ask the operator for a private desktop access file and confirm the
  address with them. Keep the file private. Anyone holding it can read
  the catalog and packages until that registry process stops.

  1. Open Apps, Manage packages, Browse registry. Choose the access file.
     Check the displayed address with the operator before clicking Connect.
  2. Choose a version from the unverified list. Obtain the publisher's
     public key through a separate trusted channel. Choose that key,
     then Download and verify. Never select a private signing key.
  3. Check the app ID, version, permissions and full publisher fingerprint.
     If they match what you expect, choose Trust and install or Trust and
     update. Use Cancel to leave the current installation unchanged.
  4. Open the application to confirm the new version. To return to the
     previous version, close the app, choose Manage and then Restore
     previous version. This keeps the app's current private data.

  No registry runs by default. You can still install signed files with
  Install or update and open installed apps offline. If the service stops,
  ask for a new access file before trying to download again. Browse registry
  requires a working system file chooser.

Your profile lives in $XDG_DATA_HOME/cavetto, normally ~/.local/share/cavetto.
Reader exports are under apps/foundation/Documents or apps/foundation/Archive
inside this profile.
Use --data-dir /path/to/profile to choose a separate private profile. Close
all windows using the profile before backing it up. Removing or rolling back
the desktop keeps your personal library, installed applications and settings.

If a window fails to open, run cavetto from a terminal to see the error.
Check your display session, runtime libraries and write access to your profile.
The installed desktop does not start a debugging or application server.
