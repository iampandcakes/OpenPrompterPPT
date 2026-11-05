// ppt-bridge.cs
//
// A tiny helper program that watches PowerPoint and prints one line of JSON
// each time the current slide (or its notes) changes. The Tauri app starts this
// program and reads what it prints.
//
// Example output, one JSON object per line:
//   {"type":"status","state":"no_powerpoint"}
//   {"type":"status","state":"no_presentation"}
//   {"type":"slide","mode":"show","slide":4,"total":20,"notes":"Hello\nworld"}
//
// "mode" is "show" while a slideshow is running, or "edit" when you are just
// looking at the deck in normal editing view (handy for testing).

using System;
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
    static string lastNotes = null;

    static void Main()
    {
        // UTF-8 without a byte-order mark, flushed after every line.
        output = new StreamWriter(Console.OpenStandardOutput(), new UTF8Encoding(false));
        output.AutoFlush = true;
        output.NewLine = "\n";

        StartParentWatcher();

        object app = null;
        DateTime lastRefresh = DateTime.UtcNow;

        while (true)
        {
            // Every 2 seconds, forget what we last said so the next poll prints
            // the current state again. That way the app still gets the notes even
            // if it started listening after PowerPoint was already open.
            if ((DateTime.UtcNow - lastRefresh).TotalSeconds >= 2)
            {
                lastStatus = null;
                lastSlide = -1;
                lastMode = null;
                lastNotes = null;
                lastRefresh = DateTime.UtcNow;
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
        string notes = GetNotes(slide);

        if (index != lastSlide || mode != lastMode || notes != lastNotes)
        {
            Emit("{\"type\":\"slide\",\"mode\":\"" + mode + "\",\"slide\":" + index +
                 ",\"total\":" + total + ",\"notes\":" + Quote(notes) + "}");
            lastSlide = index;
            lastMode = mode;
            lastNotes = notes;
            lastStatus = "ok";
        }
    }

    // Finds the notes text box on a slide's notes page and returns its text.
    static string GetNotes(dynamic slide)
    {
        string text = "";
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
                        text = shape.TextFrame.TextRange.Text;
                        break;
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

        // PowerPoint uses \r for new paragraphs and \v for soft line breaks.
        // Turn both into normal \n line breaks.
        return text.Replace("\r\n", "\n").Replace('\r', '\n').Replace('\v', '\n');
    }

    static void SetStatus(string state)
    {
        if (state == lastStatus) return;
        lastStatus = state;

        // Forget the last slide so it is announced again when it comes back.
        lastSlide = -1;
        lastMode = null;
        lastNotes = null;

        Emit("{\"type\":\"status\",\"state\":\"" + state + "\"}");
    }

    static void Emit(string line)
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

    // When the Tauri app closes, it closes our input. We notice and quit, so this
    // program never lingers in the background.
    static void StartParentWatcher()
    {
        var watcher = new Thread(() =>
        {
            try { while (Console.In.ReadLine() != null) { } } catch (Exception) { }
            Environment.Exit(0);
        });
        watcher.IsBackground = true;
        watcher.Start();
    }
}
