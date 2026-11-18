// ppt-bridge.cs
//
// A tiny helper program that watches PowerPoint and prints one line of JSON
// each time something changes. The Tauri app starts this program, reads what
// it prints, and sends it commands.
//
// WHAT IT PRINTS (one JSON object per line)
//
//   {"type":"status","state":"no_powerpoint"}
//   {"type":"status","state":"no_presentation"}
//
//   {"type":"slide","mode":"show","slide":4,"total":20,
//    "notes":"Plain text",
//    "paragraphs":[{"bullet":true,"level":1,"runs":[{"t":"Hello","b":true}]}],
//    "next":{"slide":5,"notes":"...","paragraphs":[...]}}
//
//   {"type":"clicks","slide":4,"index":1,"count":3}
//
//   {"type":"focus","powerpoint":true}
//
// "mode" is "show" while a slideshow is running, or "edit" when you are just
// looking at the deck in normal editing view (handy for testing).
//
// "notes" is the plain text (useful later for matching your voice).
// "paragraphs" is the same text with formatting: bold (b), italic (i),
// underline (u) and strikethrough (s) on each run of text, plus bullets and
// indent levels on each paragraph.
//
// "next" is the notes of the next slide that will be shown (hidden slides are
// skipped), or null on the last slide. This is the look-ahead.
//
// "clicks" says how many click steps ("builds") the current slide has, and
// which one you are on. It is only sent during a slideshow.
//
// "focus" says whether PowerPoint is the window in focus, which is where a
// clicker's keys go. It is sent whenever that changes.
//
// WHAT IT LISTENS FOR (one command per line, on its input)
//
//   next          advance, like a click on your clicker
//   previous      go back, like a click backwards
//   goto 5        jump to slide 5

using System;
using System.Collections.Generic;
using System.Collections.Concurrent;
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
    static string lastNextPlain = null;
    static int lastClickSlide = -1;
    static int lastClickIndex = -1;
    static int lastClickCount = -1;
    static DateTime lastNextCheck = DateTime.UtcNow;

    // The latest line of each kind. They are repeated every 2 seconds (see
    // Main), so the app still gets everything if it starts listening late.
    static string statusLine = null;
    static string slideLine = null;
    static string clicksLine = null;

    // Which window is in focus. These are Windows functions.
    [DllImport("user32.dll")]
    static extern IntPtr GetForegroundWindow();

    [DllImport("user32.dll")]
    static extern uint GetWindowThreadProcessId(IntPtr window, out uint processId);

    // Video and audio on the current slide (see PollVideo).
    static string videoLine = null;
    static string lastVideoJson = null;
    static DateTime lastVideoCheck = DateTime.MinValue;
    static int videoSlide = -1;
    static List<int> videoIds = new List<int>();
    static Dictionary<int, double> videoLengths = new Dictionary<int, double>();
    static string videoLengthError = "";
    static double lastVideoPosition = -1;

    static string focusLine = null;
    static int lastFocus = -1;          // -1 unknown, 0 not in focus, 1 in focus
    static string lastFocusName = "";   // the name of the program in focus
    static string reportedFocusName = null;
    static uint lastFocusProcess = 0;   // the process we last looked up
    static bool lastFocusProcessIsPowerPoint = false;

    // Commands from the app, waiting to be carried out.
    static ConcurrentQueue<string> commands = new ConcurrentQueue<string>();

    // What we know about the next slide.
    class NextInfo
    {
        public string Json = "null";
        public string Plain = "";
    }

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
            // Every 2 seconds, say the latest things again. This does not
            // touch PowerPoint, so it costs nothing.
            if ((DateTime.UtcNow - lastRepeat).TotalSeconds >= 2)
            {
                lastRepeat = DateTime.UtcNow;
                if (focusLine != null) Write(focusLine);
                if (statusLine != null)
                {
                    Write(statusLine);
                }
                else
                {
                    if (slideLine != null) Write(slideLine);
                    if (clicksLine != null) Write(clicksLine);
                    if (videoLine != null) Write(videoLine);
                }
            }

            try
            {
                if (app == null)
                {
                    // Attach to the PowerPoint that is already running.
                    app = Marshal.GetActiveObject("PowerPoint.Application");
                }
                RunCommands(app);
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

            PollFocus(app != null);

            Thread.Sleep(150);
        }
    }

    // Reports when PowerPoint gains or loses focus. Focus matters because a
    // clicker's keys go to whichever window is in focus.
    static void PollFocus(bool powerPointIsRunning)
    {
        bool focused = false;
        if (powerPointIsRunning)
        {
            try
            {
                uint processId;
                GetWindowThreadProcessId(GetForegroundWindow(), out processId);
                focused = IsPowerPointProcess(processId);
            }
            catch (Exception)
            {
                focused = false;
            }
        }

        int state = focused ? 1 : 0;
        string shownName = powerPointIsRunning ? lastFocusName : "";
        if (state == lastFocus && shownName == reportedFocusName) return;
        lastFocus = state;
        reportedFocusName = shownName;
        focusLine = "{\"type\":\"focus\",\"powerpoint\":" + (focused ? "true" : "false") +
                    ",\"process\":" + Quote(shownName) + "}";
        Write(focusLine);
    }

    // Is this process PowerPoint? The answer is remembered, so the process
    // is only looked up again when the focused window changes to another one.
    static bool IsPowerPointProcess(uint processId)
    {
        if (processId == 0) { lastFocusName = ""; return false; }
        if (processId == lastFocusProcess) return lastFocusProcessIsPowerPoint;

        bool isPowerPoint = false;
        try
        {
            string name = Process.GetProcessById((int)processId).ProcessName;
            lastFocusName = name;
            isPowerPoint = name.StartsWith("POWERPNT", StringComparison.OrdinalIgnoreCase);
        }
        catch (Exception)
        {
            // The process ended, or we are not allowed to look at it.
        }
        lastFocusProcess = processId;
        lastFocusProcessIsPowerPoint = isPowerPoint;
        return isPowerPoint;
    }

    // Looks at PowerPoint once and prints a line if anything changed.
    static void Poll(dynamic app)
    {
        dynamic slide = null;
        dynamic presentation = null;
        dynamic window = null;
        string mode = null;

        // This line throws if PowerPoint has gone away, which Main handles.
        int showCount = app.SlideShowWindows.Count;

        try
        {
            if (showCount > 0)
            {
                // A slideshow is running: use it. Collections in PowerPoint start at 1.
                window = app.SlideShowWindows[1];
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

        bool changed = index != lastSlide || mode != lastMode || plain != lastPlain;

        // While editing, the next slide's notes can change without the current
        // slide changing, so look at them every couple of seconds.
        if (!changed && mode == "edit" && (DateTime.UtcNow - lastNextCheck).TotalSeconds >= 2)
        {
            lastNextCheck = DateTime.UtcNow;
            NextInfo check = ReadNext((object)presentation, index, total, false);
            if (check.Plain != lastNextPlain) changed = true;
        }

        if (changed)
        {
            string rich = ReadRich(notesShape, plain);
            NextInfo next = ReadNext((object)presentation, index, total, true);

            EmitSlide("{\"type\":\"slide\",\"mode\":\"" + mode + "\",\"slide\":" + index +
                      ",\"total\":" + total + ",\"notes\":" + Quote(plain) +
                      ",\"paragraphs\":" + rich + ",\"next\":" + next.Json + "}");

            lastSlide = index;
            lastMode = mode;
            lastPlain = plain;
            lastNextPlain = next.Plain;
            lastStatus = "ok";
        }

        // Click steps (builds) only exist in a slideshow.
        if (mode == "show")
        {
            PollClicks((object)window, index);
            PollVideo((object)window, (object)slide, index);
        }
        else
        {
            clicksLine = null;
            lastClickSlide = -1;
            ClearVideo();
        }
    }

    // Reports how many click steps the current slide has and which one it is on.
    static void PollClicks(object windowObject, int index)
    {
        int count;
        int current;
        try
        {
            dynamic window = windowObject;
            count = window.View.GetClickCount();
            current = window.View.GetClickIndex();
        }
        catch (Exception)
        {
            return;
        }

        if (index == lastClickSlide && current == lastClickIndex && count == lastClickCount) return;
        lastClickSlide = index;
        lastClickIndex = current;
        lastClickCount = count;

        EmitClicks("{\"type\":\"clicks\",\"slide\":" + index + ",\"index\":" + current +
                   ",\"count\":" + count + "}");
    }

    // Looks for video or audio on the current slide and, if there is some,
    // reports how far through it is. Which video is "the" video is a guess:
    // the one that is moving, or else the one furthest along, or else the
    // first. Times are in milliseconds. If PowerPoint will not say, the line
    // carries an "error" message instead, so the problem can be seen.
    static void PollVideo(object windowObject, object slideObject, int index)
    {
        if ((DateTime.UtcNow - lastVideoCheck).TotalMilliseconds < 400) return;
        lastVideoCheck = DateTime.UtcNow;

        bool present = false;
        bool playing = false;
        double position = 0;
        double length = 0;
        string error = "";

        try
        {
            dynamic window = windowObject;
            dynamic slide = slideObject;

            if (index != videoSlide)
            {
                videoSlide = index;
                videoIds.Clear();
                videoLengths.Clear();
                videoLengthError = "";
                lastVideoPosition = -1;
                dynamic shapes = slide.Shapes;
                int count = shapes.Count;
                for (int i = 1; i <= count; i++)
                {
                    try
                    {
                        dynamic shape = shapes[i];
                        // Type 16 = a video or audio file.
                        if (shape.Type == 16)
                        {
                            int id = (int)shape.Id;
                            videoIds.Add(id);
                            // How long it is, in milliseconds. Asked now, while
                            // the slide is not playing, rather than every time.
                            try { videoLengths[id] = Convert.ToDouble(shape.MediaFormat.Length); }
                            catch (Exception ex2) { videoLengthError = "length: " + ex2.Message; }
                        }
                    }
                    catch (COMException)
                    {
                        // Skip shapes that can't be read.
                    }
                }
            }

            present = videoIds.Count > 0;
            if (present)
            {
                bool found = false;
                double bestPosition = -1;
                double bestLength = 0;
                foreach (int id in videoIds)
                {
                    try
                    {
                        dynamic player = window.View.Player(id);
                        double p = Convert.ToDouble(player.CurrentPosition);
                        double l = 0;
                        if (videoLengths.ContainsKey(id)) l = videoLengths[id];
                        // If the length was not known, ask the player itself.
                        if (l <= 0)
                        {
                            try { l = Convert.ToDouble(player.Duration); }
                            catch (Exception) { }
                        }
                        if (l <= 0)
                        {
                            try { l = Convert.ToDouble(player.Length); }
                            catch (Exception) { }
                        }
                        if (!found || p > bestPosition)
                        {
                            bestPosition = p;
                            bestLength = l;
                            found = true;
                        }
                    }
                    catch (Exception ex)
                    {
                        error = ex.GetType().Name + ": " + ex.Message;
                    }
                }
                if (found)
                {
                    position = bestPosition;
                    length = bestLength;
                    playing = lastVideoPosition >= 0 && position != lastVideoPosition;
                    lastVideoPosition = position;
                    error = "";
                    if (length <= 0) error = "";
                }
            }
        }
        catch (Exception ex)
        {
            error = ex.GetType().Name + ": " + ex.Message;
        }

        string json = "{\"type\":\"video\",\"present\":" + (present ? "true" : "false") +
                      ",\"playing\":" + (playing ? "true" : "false") +
                      ",\"position\":" + Math.Round(position).ToString(System.Globalization.CultureInfo.InvariantCulture) +
                      ",\"length\":" + Math.Round(length).ToString(System.Globalization.CultureInfo.InvariantCulture) +
                      ",\"error\":" + Quote(error) +
                      ",\"lengthNote\":" + Quote(length > 0 ? "" : videoLengthError) + "}";
        if (json == lastVideoJson) return;
        lastVideoJson = json;
        videoLine = json;
        Write(json);
    }

    // Says there is no video (when PowerPoint is not showing a slideshow).
    static void ClearVideo()
    {
        videoSlide = -1;
        videoIds.Clear();
        lastVideoPosition = -1;
        string json = "{\"type\":\"video\",\"present\":false,\"playing\":false,\"position\":0,\"length\":0,\"error\":\"\",\"lengthNote\":\"\"}";
        if (json == lastVideoJson) return;
        lastVideoJson = json;
        videoLine = json;
        Write(json);
    }

    // The number of the next slide that will be shown, skipping hidden slides.
    // Returns 0 if this is the last one.
    static int FindNextSlide(dynamic presentation, int index, int total)
    {
        for (int i = index + 1; i <= total; i++)
        {
            try
            {
                // Hidden is 0 when the slide is NOT hidden.
                if (presentation.Slides[i].SlideShowTransition.Hidden == 0) return i;
            }
            catch (COMException)
            {
                return i;
            }
        }
        return 0;
    }

    // Reads the notes of the next slide. With full set to false, only the
    // plain text is read, which is quicker.
    static NextInfo ReadNext(object presentationObject, int index, int total, bool full)
    {
        NextInfo info = new NextInfo();
        try
        {
            dynamic presentation = presentationObject;
            int nextIndex = FindNextSlide(presentation, index, total);
            if (nextIndex == 0) return info;

            dynamic nextSlide = presentation.Slides[nextIndex];
            object shape = FindNotesShape(nextSlide);
            string plain = ReadPlain(shape);
            info.Plain = plain;

            if (full)
            {
                string rich = ReadRich(shape, plain);
                info.Json = "{\"slide\":" + nextIndex + ",\"notes\":" + Quote(plain) +
                            ",\"paragraphs\":" + rich + "}";
            }
        }
        catch (Exception)
        {
            // If anything goes wrong, there is simply no look-ahead.
        }
        return info;
    }

    // Carries out any commands the app has sent.
    static void RunCommands(dynamic app)
    {
        string line;
        while (commands.TryDequeue(out line))
        {
            try
            {
                RunCommand(app, line);
            }
            catch (Exception)
            {
                // PowerPoint was busy, or the command did not apply. Skip it.
            }
        }
    }

    static void RunCommand(dynamic app, string line)
    {
        string[] parts = line.Split(' ');
        string verb = parts[0].ToLowerInvariant();
        int number = 0;
        bool hasNumber = parts.Length > 1 && int.TryParse(parts[1], out number);

        int showCount = app.SlideShowWindows.Count;
        if (showCount > 0)
        {
            // In a slideshow, "next" and "previous" behave like your clicker,
            // including animations on the slide.
            dynamic view = app.SlideShowWindows[1].View;
            if (verb == "next") view.Next();
            else if (verb == "previous") view.Previous();
            else if (verb == "goto" && hasNumber) view.GotoSlide(number);
        }
        else if (app.Windows.Count > 0)
        {
            dynamic view = app.ActiveWindow.View;
            int current = view.Slide.SlideIndex;
            int total = app.ActivePresentation.Slides.Count;
            if (verb == "next" && current < total) view.GotoSlide(current + 1);
            else if (verb == "previous" && current > 1) view.GotoSlide(current - 1);
            else if (verb == "goto" && hasNumber && number >= 1 && number <= total) view.GotoSlide(number);
        }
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

        // Forget everything about the last slide so it is announced again when
        // it comes back.
        lastSlide = -1;
        lastMode = null;
        lastPlain = null;
        lastNextPlain = null;
        lastClickSlide = -1;
        lastClickIndex = -1;
        lastClickCount = -1;

        slideLine = null;
        clicksLine = null;
        statusLine = "{\"type\":\"status\",\"state\":\"" + state + "\"}";
        Write(statusLine);
    }

    static void EmitSlide(string line)
    {
        slideLine = line;
        statusLine = null;
        Write(line);
    }

    static void EmitClicks(string line)
    {
        clicksLine = line;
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

    // Two jobs, both on background threads:
    //  1. Quit when the app that started us goes away. The app passes us its
    //     process number, and when that process ends, so do we.
    //  2. Listen for commands from the app, such as "next". If the app closes
    //     our input pipe, we quit too.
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

        var inputReader = new Thread(() =>
        {
            try
            {
                string line;
                while ((line = Console.In.ReadLine()) != null)
                {
                    line = line.Trim();
                    if (line.Length > 0) commands.Enqueue(line);
                }
            }
            catch (Exception) { }
            Environment.Exit(0);
        });
        inputReader.IsBackground = true;
        inputReader.Start();
    }
}
