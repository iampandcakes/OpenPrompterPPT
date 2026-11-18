# Testing two-laptop mode on one computer

Run the first copy as normal (`npm run tauri dev`). Leave that window open: it also serves the page
the second copy shows.

Start the second copy in another PowerShell window, with its own profile (its own settings and presets):

    cd C:\Users\mrseb\OpenPrompterPPT
    $env:OPPPT_PROFILE = "display"
    .\src-tauri\target\debug\OpenPrompterPPT.exe

For a third copy, use a different name (for example "display2").

In the second copy's Settings:
- Keyboard: untick "Use keyboard shortcuts on this laptop" (or rebind its keys), so it does not fight the first copy.
- Keyboard: change the OSC port to 9001 and restart that copy, so Companion/OSC tests reach the right one.
- Network: set the job to Display, address 127.0.0.1, the host's code.

Things worth trying: a wrong code; stop the host and start it again (the display should reconnect);
close and reopen PowerPoint; send `/prompter/next` to port 9001 (the display) and watch PowerPoint move;
connect two or three displays at once; change the code on the host while connected.
