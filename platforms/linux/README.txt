Cavetto for Linux

Choose the Debian package or the portable archive. Check the downloaded file
against SHA256SUMS from a trusted source before installing. This local build
has no distribution signature. Package checksums detect damage and cannot
establish a publisher's identity.

Debian users
  From the download directory install the .deb with your package manager.
  Open Cavetto in the applications menu. Install a newer .deb the same way.
  Remove the package with your package manager to keep your personal files.

Portable archive
  Use a 64-bit Linux desktop with Wayland or X11 and Vulkan. On Debian 13
  install libvulkan1, mesa-vulkan-drivers or your GPU's Vulkan driver,
  libxcb1, libxkbcommon0, libxkbcommon-x11-0, libstdc++6, zlib1g, libgcc-s1,
  libx11-xcb1, libxcursor1, libwayland-client0, libfontconfig1 and fonts.
  Install fonts-noto-cjk for Chinese, mpv for local video playback, and
  zenity for graphical startup errors. The per-user installer uses Python 3.
  You can also run ./cavetto from the extracted directory directly.

  From the extracted directory, without sudo, run
    ./install

  Then open Cavetto in the applications menu or run
    ~/.local/bin/cavetto

  To update, close Cavetto and run ./install from a new verified download.
  Check the installed build or switch back to the previous desktop with
    ~/.local/bin/cavetto-manage --status
    ~/.local/bin/cavetto-manage --rollback

  To remove the desktop files without removing your data, run
    ~/.local/bin/cavetto-manage --uninstall

  Keep the same HOME and XDG_DATA_HOME for these commands. The installer
  leaves other programs' files untouched and stops on conflicting paths.
  Desktop rollback changes the executable and its built-in assets only.
  It cannot restore data or undo upgrades made to your profile.

First steps
  In Reader, add an article to the board. Use Save as, then Documents or
  Archive. Open Files to find it. Reopen Cavetto to check your saved work.
  To read an RSS or Atom file, run cavetto --feed "/path/to/feed.xml".
  To run a signed application installed for you, run cavetto --app APP_ID.
  --check verifies the embedded resources without creating your profile.
  --check --app APP_ID instead verifies that user's installed application.

Your profile lives in $XDG_DATA_HOME/cavetto, normally ~/.local/share/cavetto.
Use --data-dir /path/to/profile to choose a separate private profile. Close
all windows using the profile before backing it up. Removing or rolling back
the desktop keeps your personal library, installed applications and settings.

If a window fails to open, run cavetto from a terminal to see the error.
Check your display session, Vulkan driver and write access to your profile.
The installed desktop does not start a debugging or application server.
