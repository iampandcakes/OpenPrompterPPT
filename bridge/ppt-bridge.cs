// ppt-bridge.cs
//
// A tiny helper program that watches PowerPoint and prints one line of JSON
// each time the current slide (or its notes) changes. The Tauri app starts this
// program and reads what it prints.
//
// Example output, one JSON object per line:
//   {"type":"status","state":"no_powerpoint"}
//   {"type":"status","state":"no_presentation"}
//   {"type":"slide","mode":"show","slide":4,"total":20,"notes":"Plain text",
//    "paragraphs":[{"bullet":true,"level":1,"runs":[{"t":"Hello","b":true}]}]}
//
// "mode" is "show" while a slideshow is running, or "edit" when you are just
// looking at the deck in normal editing view (handy for testing).
//
// "notes" is the plain text (useful later for matching your voice).
// "paragraphs" is the same text with formatting: bold (b), italic (i),
// underline (u) and strikethrough (s) on each run of text, plus bullets and
// indent levels on each paragraph.

using System;
using System.Diagnostics;
using System.IO;
using System.Runtime.InteropServices;
using System.Text;
using System.Threading;

static class Program
{
    static StreamWriter output;

    // What we last told the app, so we only print when something changes.
    static string lastStatus = null;
    static int lastSlide = -1;
    static string lastMode = null;
    static string lastPlain = null;
    static string lastLine = null;

    static void Main(string[] args)
    {
        // UTF-8 without a byte-order mark, flushed after every line.
        output = new StreamWriter(Console.OpenStandardOutput(), new UTF8Encoding(false));
        output.AutoFlush = true;
        output.NewLine = "\n";

        StartParentWatcher(args);

        object app = null;
        DateTime lastRepeat = DateTime.UtcNow;

        while (true)
        {
            // Every 2 seconds, say the last thing again. That way the app still
            // gets the notes even if it started listening after PowerPoint was
            // already open. This does not touch PowerPoint, so it costs nothing.
            if ((DateTime.UtcNow - lastRepeat).TotalSeconds >= 2)
            {
                lastRepeat = DateTime.UtcNow;
                if (lastLine != null) Write(lastLine);
            }

            try
            {
                if (app == null)
                {
                    // Attach to the PowerPoint that is already running.
                    app = Marshal.GetActiveObject("PowerPoint.Application");
                }
                Poll(app);
            }
            catch (COMException ex)
            {
                bool powerPointIsBusy =
                    ex.ErrorCode == unchecked((int)0x80010001) ||
                    ex.ErrorCode == unchecked((int)0x8001010A);

                // If PowerPoint is just busy for a moment, try again next loop.
                // Otherwise assume it has closed and look for it again.
                if (!powerPointIsBusy)
                {
                    app = null;
                    SetStatus("no_powerpoint");
                }
            }
            catch (Exception)
            {
                app = null;
                SetStatus("no_powerpoint");
            }

            Thread.Sleep(150);
        }
    }

    // Looks at PowerPoint once and prints a line if anything changed.
    static void Poll(dynamic app)
    {
        dynamic slide = null;
        dynamic presentation = null;
        string mode = null;

        // This line throws if PowerPoint has gone away, which Main handles.
        int showCount = app.SlideShowWindows.Count;

        try
        {
            if (showCount > 0)
            {
                // A slideshow is running: use it. Collections in PowerPoint start at 1.
                dynamic window = app.SlideShowWindows[1];
                presentation = window.Presentation;
                slide = window.View.Slide;
                mode = "show";
            }
            else if (app.Windows.Count > 0)
            {
                // No slideshow, but a deck is open in the normal editing window.
                presentation = app.ActivePresentation;
                slide = app.ActiveWindow.View.Slide;
                mode = "edit";
            }
        }
        catch (COMException)
        {
            // For example, Slide Sorter view has no single "current slide".
            mode = null;
        }

        if (mode == null)
        {
            SetStatus("no_presentation");
            return;
        }

        int index = slide.SlideIndex;
        int total = presentation.Slides.Count;

        // Quick check first: read only the plain text. The slower formatted
        // read below only happens when the slide or its text has changed, so
        // PowerPoint is not kept busy while you present.
        object notesShape = FindNotesShape(slide);
        string plain = ReadPlain(notesShape);

        if (index == lastSlide && mode == lastMode && plain == lastPlain) return;

        string rich = ReadRich(notesShape, plain);

        Emit("{\"type\":\"slide\",\"mode\":\"" + mode + "\",\"slide\":" + index +
             ",\"total\":" + total + ",\"notes\":" + Quote(plain) +
             ",\"paragraphs\":" + rich + "}");

        lastSlide = index;
        lastMode = mode;
        lastPlain = plain;
        lastStatus = "ok";
    }

    // Finds the notes text box on a slide's notes page. Returns null if none.
    static object FindNotesShape(dynamic slide)
    {
        try
        {
            dynamic shapes = slide.NotesPage.Shapes;
            int count = shapes.Count;
            for (int i = 1; i <= count; i++)
            {
                dynamic shape = shapes[i];
                try
                {
                    // Type 14 = placeholder, placeholder type 2 = the notes body.
                    if (shape.Type == 14 && shape.PlaceholderFormat.Type == 2 && shape.HasTextFrame != 0)
                    {
                        return (object)shape;
                    }
                }
                catch (COMException)
                {
                    // Skip shapes that can't be read.
                }
            }
        }
        catch (COMException)
        {
            // No notes page available.
        }
        return null;
    }

    // The notes as plain text, with normal \n line breaks.
    static string ReadPlain(object shapeObject)
    {
        if (shapeObject == null) return "";
        try
        {
            dynamic shape = shapeObject;
            string raw = shape.TextFrame.TextRange.Text;
            return Clean(raw);
        }
        catch (COMException)
        {
            return "";
        }
    }

    // PowerPoint uses \r for new paragraphs and \v for soft line breaks.
    // Turn both into normal \n line breaks.
    static string Clean(string text)
    {
        return text.Replace("\r\n", "\n").Replace('\r', '\n').Replace('\v', '\n');
    }

    // The notes as a JSON list of paragraphs, each with its runs of formatted text.
    // If anything goes wrong we fall back to plain paragraphs with no formatting,
    // so the notes always show up.
    static string ReadRich(object shapeObject, string plain)
    {
        if (shapeObject == null) return "[]";
        try
        {
            dynamic shape = shapeObject;
            // TextFrame2 is the newer text API. It knows about strikethrough.
            object textRange = shape.TextFrame2.TextRange;
            return RichFromTextRange(textRange);
        }
        catch (Exception)
        {
            return PlainAsParagraphs(plain);
        }
    }

    static string RichFromTextRange(object textRangeObject)
    {
        dynamic textRange = textRangeObject;
        var sb = new StringBuilder("[");

        int paragraphCount = textRange.Paragraphs.Count;
        for (int p = 1; p <= paragraphCount; p++)
        {
            dynamic paragraph = textRange.Paragraphs(p, 1);
            bool bullet = paragraph.ParagraphFormat.Bullet.Visible != 0;
            int level = paragraph.ParagraphFormat.IndentLevel;

            if (p > 1) sb.Append(",");
            sb.Append("{\"bullet\":" + (bullet ? "true" : "false") +
                      ",\"level\":" + level + ",\"runs\":[");

            // A "run" is a stretch of text that shares the same formatting.
            bool firstRun = true;
            int runCount = paragraph.Runs.Count;
            for (int r = 1; r <= runCount; r++)
            {
                dynamic run = paragraph.Runs(r, 1);
                string text = run.Text;
                text = text.Replace("\r", "").Replace('\v', '\n');
                if (text.Length == 0) continue;

                dynamic font = run.Font;
                if (!firstRun) sb.Append(",");
                firstRun = false;

                sb.Append("{\"t\":" + Quote(text));
                if (font.Bold != 0) sb.Append(",\"b\":true");
                if (font.Italic != 0) sb.Append(",\"i\":true");
                if (font.UnderlineStyle != 0) sb.Append(",\"u\":true");
                if (font.Strike != 0) sb.Append(",\"s\":true");
                sb.Append("}");
            }

            sb.Append("]}");
        }

        return sb.Append("]").ToString();
    }

    // Plain text turned into the same paragraph format, with no formatting.
    static string PlainAsParagraphs(string plain)
    {
        var sb = new StringBuilder("[");
        string[] lines = plain.Split('\n');
        for (int i = 0; i < lines.Length; i++)
        {
            if (i > 0) sb.Append(",");
            sb.Append("{\"bullet\":false,\"level\":1,\"runs\":[");
            if (lines[i].Length > 0) sb.Append("{\"t\":" + Quote(lines[i]) + "}");
            sb.Append("]}");
        }
        return sb.Append("]").ToString();
    }

    static void SetStatus(string state)
    {
        if (state == lastStatus) return;
        lastStatus = state;

        // Forget the last slide so it is announced again when it comes back.
        lastSlide = -1;
        lastMode = null;
        lastPlain = null;

        Emit("{\"type\":\"status\",\"state\":\"" + state + "\"}");
    }

    // Prints a line and remembers it so it can be repeated every 2 seconds.
    static void Emit(string line)
    {
        lastLine = line;
        Write(line);
    }

    static void Write(string line)
    {
        try
        {
            output.WriteLine(line);
        }
        catch (IOException)
        {
            // The app that started us has closed the pipe, so there is no one to talk to.
            Environment.Exit(0);
        }
    }

    // Turns text into a JSON string literal, including the surrounding quotes.
    static string Quote(string text)
    {
        var sb = new StringBuilder("\"");
        foreach (char c in text)
        {
            switch (c)
            {
                case '"': sb.Append("\\\""); break;
                case '\\': sb.Append("\\\\"); break;
                case '\n': sb.Append("\\n"); break;
                case '\t': sb.Append("\\t"); break;
                default:
                    if (c < ' ') sb.Append("\\u" + ((int)c).ToString("x4"));
                    else sb.Append(c);
                    break;
            }
        }
        return sb.Append('"').ToString();
    }

    // Makes sure this program never lingers in the background after the app closes.
    // There are two checks, so if one fails the other still works:
    //  1. The app passes us its process number. When that process ends, we quit.
    //  2. When the app closes our input pipe, we quit.
    static void StartParentWatcher(string[] args)
    {
        int parentId;
        if (args.Length > 0 && int.TryParse(args[0], out parentId))
        {
            var processWatcher = new Thread(() =>
            {
                try { Process.GetProcessById(parentId).WaitForExit(); }
                catch (Exception) { }   // the process is already gone
                Environment.Exit(0);
            });
            processWatcher.IsBackground = true;
            processWatcher.Start();
        }

        var inputWatcher = new Thread(() =>
        {
            try { while (Console.In.ReadLine() != null) { } } catch (Exception) { }
            Environment.Exit(0);
        });
        inputWatcher.IsBackground = true;
        inputWatcher.Start();
    }
}
