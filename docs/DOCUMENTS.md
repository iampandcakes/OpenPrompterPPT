# Word and PDF scripts

OpenPrompterPPT can read a Word (.docx) or PDF script instead of PowerPoint notes. The whole
document is shown as one continuous scroll, with the same text size, colours, speed and voice
follow as notes.

## Opening a script
<img src="images/Open%20Documents.png" alt="The Open menu with recent documents" width="320">

- Click **Open** in the top bar, then **Open Word or PDF...**, or
- drop the file onto the teleprompter window, or
- pick it from the **Recent** list in the same menu (the last 8 files; a file that has been moved
  or deleted shows as missing).

While a script is open the top bar shows its name, and the link reads **Document**.

## While it is open
- The script takes the place of PowerPoint. Slide changes, builds and video times are ignored, and
  slide hotkeys and OSC slide commands do nothing.
- Save the file again in Word (or replace the PDF) and the text updates within a second or two,
  keeping your place.
- Page breaks and section breaks in Word, and pages in a PDF, show as a thin divider line.

To go back to PowerPoint, click **Document**, then **Close document, back to PowerPoint**.

## What is kept from the file
- **Word**: paragraphs, headings (shown in bold), bullet and numbered lists, bold, italic, underline
  and strikethrough. Pictures, text boxes and comments are left out. Tables are read row by row,
  each cell as its own line.
- **PDF**: the text only. Paragraphs are rebuilt from the lines on the page, so check a new PDF
  before a show. A scanned PDF (a picture of text) has no text to read, and you will see a message
  saying so.
- Older formats (.doc, .rtf, .odt) are not read. Save them as .docx in Word first.

## Two laptops
Open the script on the **host**. The display laptop shows it like notes. A display cannot open a
script itself.

## Companion and OSC
The Companion module (0.1.10 and later) has a **Word / PDF scripts** section in its Presets tab:

- **Open script / Back to PowerPoint**: closes the open script, or opens the newest one in the
  Recent list. It turns green while a script is open.
- **Recent 1, 2 and 3**: open that script from the Recent list (1 is the newest).
- **Close script**, and a button that shows the open script's name.

The PowerPoint status button shows **DOCUMENT** while a script is open, and does not turn red or
amber for PowerPoint then.

Buttons can only open files from the Recent list, never a file path, so nobody on the network can
open any file on the computer. Open a script once by hand to put it in the list.

On a display laptop the buttons ask the host to open or close the script.

The OSC commands, for other controllers:

| Address | Does |
|---|---|
| `/prompter/document/toggle` | Close the script, or open the newest recent one |
| `/prompter/document/recent` with a number | Open that recent script (1 is the newest; no number means 1) |
| `/prompter/document/recent/2` | The same, with the number in the address |
| `/prompter/document/close` | Close the script and go back to PowerPoint |

What happened shows briefly on the teleprompter, for example "Opened Talk.docx" or "There is no
recent document 3".
