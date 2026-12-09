// Switchbay spike harness: raw ConPTY + Job Object probe (S-01, S-02, S-11, S-17).
// Build: build.ps1 (csc.exe from .NET Framework 4.x, C# 5; no SDK needed).
// Modes:
//   capture  [opts] --cmd "<full command line>"     run one process in a pseudoconsole, record output bytes
//   ctrl     --pid P --event c|break [--group G] [--log F]   FreeConsole+AttachConsole+GenerateConsoleCtrlEvent
//   race     --n N --mode suspended|post [--delay-us U] [--cmd "..."]  count grandchildren escaping the job
//   intree   --pid P                                 list descendants of P (parent-pid walk) for orphan checks
// capture options:
//   --flags N          CreatePseudoConsole flags (1=INHERIT_CURSOR 2=RESIZE_QUIRK 4=WIN32_INPUT_MODE 8=PASSTHROUGH). default 7 (= portable-pty 0.9.0)
//   --app PATH         lpApplicationName (default NULL)
//   --out FILE         raw output bytes; FILE.events.txt gets the timeline
//   --timeout MS       kill (TerminateJobObject) after MS (default 15000)
//   --respond MODE     none|cpr|all : answer queries seen in output like the Switchbay daemon would
//   --send-at MS=HEX   write HEX bytes to the input pipe at MS after spawn (repeatable)
//   --send-on TXT=HEX  write HEX bytes once output contains ASCII TXT (repeatable)
//   --resize-at MS=CxR ResizePseudoConsole at MS
//   --suspended        CREATE_SUSPENDED + AssignProcessToJobObject + ResumeThread (else assign after spawn)
//   --no-stdhandles    do NOT set STARTF_USESTDHANDLES/INVALID_HANDLE_VALUE (portable-pty sets them)
//   --new-group        CREATE_NEW_PROCESS_GROUP
//   --clear-ctrl-ignore call SetConsoleCtrlHandler(NULL,FALSE) before spawning (clears inherited Ctrl+C ignore flag)
//   --kill-at MS       TerminateJobObject at MS, then report surviving descendants
//   --pidfile FILE     write child pid there right after spawn
//   --cols C --rows R  initial size (default 120x30)
using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.IO;
using System.Runtime.InteropServices;
using System.Text;
using System.Threading;
using Microsoft.Win32.SafeHandles;

static class N
{
    [StructLayout(LayoutKind.Sequential)] public struct COORD { public short X, Y; }

    [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
    public struct STARTUPINFO
    {
        public int cb; public string lpReserved, lpDesktop, lpTitle;
        public int dwX, dwY, dwXSize, dwYSize, dwXCountChars, dwYCountChars, dwFillAttribute, dwFlags;
        public short wShowWindow, cbReserved2; public IntPtr lpReserved2, hStdInput, hStdOutput, hStdError;
    }
    [StructLayout(LayoutKind.Sequential)]
    public struct STARTUPINFOEX { public STARTUPINFO StartupInfo; public IntPtr lpAttributeList; }
    [StructLayout(LayoutKind.Sequential)]
    public struct PROCESS_INFORMATION { public IntPtr hProcess, hThread; public int dwProcessId, dwThreadId; }

    [StructLayout(LayoutKind.Sequential)]
    public struct JOBOBJECT_BASIC_LIMIT_INFORMATION
    {
        public long PerProcessUserTimeLimit, PerJobUserTimeLimit; public uint LimitFlags;
        public UIntPtr MinimumWorkingSetSize, MaximumWorkingSetSize; public uint ActiveProcessLimit;
        public UIntPtr Affinity; public uint PriorityClass, SchedulingClass;
    }
    [StructLayout(LayoutKind.Sequential)]
    public struct IO_COUNTERS { public ulong a, b, c, d, e, f; }
    [StructLayout(LayoutKind.Sequential)]
    public struct JOBOBJECT_EXTENDED_LIMIT_INFORMATION
    {
        public JOBOBJECT_BASIC_LIMIT_INFORMATION Basic; public IO_COUNTERS Io;
        public UIntPtr ProcessMemoryLimit, JobMemoryLimit, PeakProcessMemoryUsed, PeakJobMemoryUsed;
    }
    [StructLayout(LayoutKind.Sequential)]
    public struct JOBOBJECT_ASSOCIATE_COMPLETION_PORT { public IntPtr Key, Port; }

    [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
    public struct PROCESSENTRY32
    {
        public int dwSize, cntUsage, th32ProcessID; public IntPtr th32DefaultHeapID;
        public int th32ModuleID, cntThreads, th32ParentProcessID, pcPriClassBase, dwFlags;
        [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 260)] public string szExeFile;
    }

    [DllImport("kernel32.dll", EntryPoint = "CreatePseudoConsole")] static extern int K32CreatePseudoConsole(COORD size, IntPtr hIn, IntPtr hOut, uint flags, out IntPtr hpc);
    [DllImport("kernel32.dll", EntryPoint = "ResizePseudoConsole")] static extern int K32ResizePseudoConsole(IntPtr hpc, COORD size);
    [DllImport("kernel32.dll", EntryPoint = "ClosePseudoConsole")] static extern void K32ClosePseudoConsole(IntPtr hpc);
    [DllImport("kernel32.dll", SetLastError = true, CharSet = CharSet.Unicode)] static extern IntPtr LoadLibraryW(string path);
    [DllImport("kernel32.dll", CharSet = CharSet.Ansi)] static extern IntPtr GetProcAddress(IntPtr mod, string name);
    public delegate int CreatePCFn(COORD size, IntPtr hIn, IntPtr hOut, uint flags, out IntPtr hpc);
    public delegate int ResizePCFn(IntPtr hpc, COORD size);
    public delegate void ClosePCFn(IntPtr hpc);
    static CreatePCFn cpc; static ResizePCFn rpc; static ClosePCFn clpc;
    // --conpty-dll PATH: use a sideloaded conpty.dll (OpenConsole NuGet package; OpenConsole.exe must sit next to it), as portable-pty does.
    public static string UseConptyDll(string path)
    {
        IntPtr m = LoadLibraryW(path); if (m == IntPtr.Zero) throw new Exception("LoadLibrary " + path + " err=" + Marshal.GetLastWin32Error());
        cpc = (CreatePCFn)Marshal.GetDelegateForFunctionPointer(GetProcAddress(m, "CreatePseudoConsole"), typeof(CreatePCFn));
        rpc = (ResizePCFn)Marshal.GetDelegateForFunctionPointer(GetProcAddress(m, "ResizePseudoConsole"), typeof(ResizePCFn));
        clpc = (ClosePCFn)Marshal.GetDelegateForFunctionPointer(GetProcAddress(m, "ClosePseudoConsole"), typeof(ClosePCFn));
        return path;
    }
    public static int CreatePseudoConsole(COORD size, IntPtr hIn, IntPtr hOut, uint flags, out IntPtr hpc) { return cpc != null ? cpc(size, hIn, hOut, flags, out hpc) : K32CreatePseudoConsole(size, hIn, hOut, flags, out hpc); }
    public static int ResizePseudoConsole(IntPtr hpc, COORD size) { return rpc != null ? rpc(hpc, size) : K32ResizePseudoConsole(hpc, size); }
    public static void ClosePseudoConsole(IntPtr hpc) { if (clpc != null) clpc(hpc); else K32ClosePseudoConsole(hpc); }
    [DllImport("kernel32.dll", SetLastError = true)] public static extern bool CreatePipe(out IntPtr r, out IntPtr w, IntPtr sa, int size);
    [DllImport("kernel32.dll", SetLastError = true)] public static extern bool InitializeProcThreadAttributeList(IntPtr list, int count, int flags, ref IntPtr size);
    [DllImport("kernel32.dll", SetLastError = true)] public static extern bool UpdateProcThreadAttribute(IntPtr list, uint flags, IntPtr attr, IntPtr value, IntPtr size, IntPtr prev, IntPtr ret);
    [DllImport("kernel32.dll")] public static extern void DeleteProcThreadAttributeList(IntPtr list);
    [DllImport("kernel32.dll", SetLastError = true, CharSet = CharSet.Unicode)]
    public static extern bool CreateProcessW(string app, StringBuilder cmd, IntPtr pa, IntPtr ta, bool inherit, uint flags, IntPtr env, string cwd, ref STARTUPINFOEX si, out PROCESS_INFORMATION pi);
    [DllImport("kernel32.dll", SetLastError = true)] public static extern uint ResumeThread(IntPtr h);
    [DllImport("kernel32.dll", SetLastError = true)] public static extern bool CloseHandle(IntPtr h);
    [DllImport("kernel32.dll", SetLastError = true)] public static extern uint WaitForSingleObject(IntPtr h, uint ms);
    [DllImport("kernel32.dll", SetLastError = true)] public static extern bool GetExitCodeProcess(IntPtr h, out uint code);
    [DllImport("kernel32.dll", SetLastError = true, CharSet = CharSet.Unicode)] public static extern IntPtr CreateJobObjectW(IntPtr sa, string name);
    [DllImport("kernel32.dll", SetLastError = true)] public static extern bool SetInformationJobObject(IntPtr job, int cls, ref JOBOBJECT_EXTENDED_LIMIT_INFORMATION info, int len);
    [DllImport("kernel32.dll", SetLastError = true)] public static extern bool SetInformationJobObject(IntPtr job, int cls, ref JOBOBJECT_ASSOCIATE_COMPLETION_PORT info, int len);
    [DllImport("kernel32.dll", SetLastError = true)] public static extern bool AssignProcessToJobObject(IntPtr job, IntPtr proc);
    [DllImport("kernel32.dll", SetLastError = true)] public static extern bool TerminateJobObject(IntPtr job, uint code);
    [DllImport("kernel32.dll", SetLastError = true)] public static extern bool IsProcessInJob(IntPtr proc, IntPtr job, out bool result);
    [DllImport("kernel32.dll", SetLastError = true)] public static extern IntPtr CreateIoCompletionPort(IntPtr file, IntPtr existing, UIntPtr key, uint threads);
    [DllImport("kernel32.dll", SetLastError = true)] public static extern bool GetQueuedCompletionStatus(IntPtr port, out uint bytes, out UIntPtr key, out IntPtr ov, uint ms);
    [DllImport("kernel32.dll", SetLastError = true)] public static extern IntPtr OpenProcess(uint access, bool inherit, int pid);
    [DllImport("kernel32.dll", SetLastError = true)] public static extern bool TerminateProcess(IntPtr h, uint code);
    [DllImport("kernel32.dll", SetLastError = true)] public static extern IntPtr CreateToolhelp32Snapshot(uint flags, int pid);
    [DllImport("kernel32.dll", SetLastError = true, CharSet = CharSet.Unicode)] public static extern bool Process32FirstW(IntPtr snap, ref PROCESSENTRY32 pe);
    [DllImport("kernel32.dll", SetLastError = true, CharSet = CharSet.Unicode)] public static extern bool Process32NextW(IntPtr snap, ref PROCESSENTRY32 pe);
    [DllImport("kernel32.dll", SetLastError = true)] public static extern bool FreeConsole();
    [DllImport("kernel32.dll", SetLastError = true)] public static extern bool AttachConsole(int pid);
    [DllImport("kernel32.dll", SetLastError = true)] public static extern bool SetConsoleCtrlHandler(IntPtr handler, bool add);
    public delegate bool HandlerRoutine(uint ctrlType);
    [DllImport("kernel32.dll", SetLastError = true)] public static extern bool SetConsoleCtrlHandler(HandlerRoutine handler, bool add);
    [DllImport("kernel32.dll", SetLastError = true)] public static extern bool GenerateConsoleCtrlEvent(uint ev, uint group);
    [DllImport("kernel32.dll")] public static extern IntPtr GetConsoleWindow();
    [DllImport("kernel32.dll")] public static extern uint GetConsoleProcessList(uint[] list, uint count);

    public const uint EXTENDED_STARTUPINFO_PRESENT = 0x00080000, CREATE_SUSPENDED = 0x4, CREATE_UNICODE_ENVIRONMENT = 0x400, CREATE_NEW_PROCESS_GROUP = 0x200;
    public const int STARTF_USESTDHANDLES = 0x100;
    public static readonly IntPtr PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE = (IntPtr)0x00020016;
    public const uint JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE = 0x2000, JOB_OBJECT_LIMIT_DIE_ON_UNHANDLED_EXCEPTION = 0x400;
    public static readonly IntPtr INVALID_HANDLE_VALUE = (IntPtr)(-1);
}

class Job
{
    public IntPtr H, Port;
    public Job()
    {
        H = N.CreateJobObjectW(IntPtr.Zero, null);
        var info = new N.JOBOBJECT_EXTENDED_LIMIT_INFORMATION();
        info.Basic.LimitFlags = N.JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE | N.JOB_OBJECT_LIMIT_DIE_ON_UNHANDLED_EXCEPTION;
        if (!N.SetInformationJobObject(H, 9, ref info, Marshal.SizeOf(info))) throw new Exception("SetInformationJobObject " + Marshal.GetLastWin32Error());
        Port = N.CreateIoCompletionPort(N.INVALID_HANDLE_VALUE, IntPtr.Zero, UIntPtr.Zero, 1);
        var cp = new N.JOBOBJECT_ASSOCIATE_COMPLETION_PORT(); cp.Key = H; cp.Port = Port;
        if (!N.SetInformationJobObject(H, 7, ref cp, Marshal.SizeOf(cp))) throw new Exception("assoc port " + Marshal.GetLastWin32Error());
    }
    // Drains job messages; returns list like "NEW_PROCESS:1234".
    public List<string> Drain(uint waitMs)
    {
        var l = new List<string>(); uint msg; UIntPtr key; IntPtr ov;
        while (N.GetQueuedCompletionStatus(Port, out msg, out key, out ov, waitMs))
        {
            string name = msg == 4 ? "ACTIVE_PROCESS_ZERO" : msg == 6 ? "NEW_PROCESS" : msg == 7 ? "EXIT_PROCESS" : msg == 8 ? "ABNORMAL_EXIT_PROCESS" : "MSG" + msg;
            l.Add(name + ":" + ov.ToInt64());
            waitMs = Math.Min(waitMs, 50);
        }
        return l;
    }
}

class Proc
{
    public static List<N.PROCESSENTRY32> Snapshot()
    {
        var res = new List<N.PROCESSENTRY32>();
        IntPtr s = N.CreateToolhelp32Snapshot(2, 0);
        var pe = new N.PROCESSENTRY32(); pe.dwSize = Marshal.SizeOf(typeof(N.PROCESSENTRY32));
        if (N.Process32FirstW(s, ref pe)) do { res.Add(pe); pe = new N.PROCESSENTRY32(); pe.dwSize = Marshal.SizeOf(typeof(N.PROCESSENTRY32)); } while (N.Process32NextW(s, ref pe));
        N.CloseHandle(s);
        return res;
    }
    public static List<N.PROCESSENTRY32> Descendants(int root)
    {
        var all = Snapshot(); var set = new HashSet<int> { root }; var res = new List<N.PROCESSENTRY32>();
        bool grew = true;
        while (grew) { grew = false; foreach (var p in all) if (!set.Contains(p.th32ProcessID) && set.Contains(p.th32ParentProcessID) && p.th32ProcessID != 0) { set.Add(p.th32ProcessID); res.Add(p); grew = true; } }
        return res;
    }
}

class Session
{
    public IntPtr Hpc, InW, OutR, HProc, HThread; public int Pid; public Job Job;
    public MemoryStream Out = new MemoryStream(); public object Lock = new object();
    public Stopwatch Sw = Stopwatch.StartNew(); public StringBuilder Ev = new StringBuilder();
    public FileStream InStream; Thread reader; public volatile bool ReaderDone;
    public string RespondMode = "none"; int scanPos = 0;
    public double AssignWindowUs;

    public void E(string s) { lock (Ev) Ev.AppendFormat("{0,8:F1}ms {1}\n", Sw.Elapsed.TotalMilliseconds, s); }

    public static Session Start(string app, string cmd, uint pcFlags, short cols, short rows, bool suspended, bool stdHandles, bool newGroup, int delayUs, bool withJob, string respond)
    {
        var s = new Session();
        s.RespondMode = respond; // must be set BEFORE the reader starts: with INHERIT_CURSOR conhost blocks the client until the CPR is answered
        IntPtr inR, outW;
        if (!N.CreatePipe(out inR, out s.InW, IntPtr.Zero, 0)) throw new Exception("CreatePipe");
        if (!N.CreatePipe(out s.OutR, out outW, IntPtr.Zero, 0)) throw new Exception("CreatePipe");
        var c = new N.COORD(); c.X = cols; c.Y = rows;
        int hr = N.CreatePseudoConsole(c, inR, outW, pcFlags, out s.Hpc);
        if (hr != 0) throw new Exception("CreatePseudoConsole hr=0x" + hr.ToString("x"));
        N.CloseHandle(inR); N.CloseHandle(outW); // conhost holds its own duplicates
        s.E("CreatePseudoConsole ok flags=0x" + pcFlags.ToString("x"));
        s.InStream = new FileStream(new SafeFileHandle(s.InW, true), FileAccess.Write, 1, false);
        s.reader = new Thread(s.ReadLoop); s.reader.IsBackground = true; s.reader.Start();
        if (withJob) s.Job = new Job();

        IntPtr size = IntPtr.Zero;
        N.InitializeProcThreadAttributeList(IntPtr.Zero, 1, 0, ref size);
        IntPtr list = Marshal.AllocHGlobal(size);
        if (!N.InitializeProcThreadAttributeList(list, 1, 0, ref size)) throw new Exception("InitPTAL " + Marshal.GetLastWin32Error());
        // NB: lpValue is the HPCON value itself (not a pointer to it), cbSize = sizeof(HPCON).
        if (!N.UpdateProcThreadAttribute(list, 0, N.PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE, s.Hpc, (IntPtr)IntPtr.Size, IntPtr.Zero, IntPtr.Zero)) throw new Exception("UpdatePTA " + Marshal.GetLastWin32Error());
        var si = new N.STARTUPINFOEX();
        si.StartupInfo.cb = Marshal.SizeOf(typeof(N.STARTUPINFOEX));
        if (stdHandles) { si.StartupInfo.dwFlags = N.STARTF_USESTDHANDLES; si.StartupInfo.hStdInput = si.StartupInfo.hStdOutput = si.StartupInfo.hStdError = N.INVALID_HANDLE_VALUE; }
        si.lpAttributeList = list;
        uint flags = N.EXTENDED_STARTUPINFO_PRESENT | (suspended ? N.CREATE_SUSPENDED : 0) | (newGroup ? N.CREATE_NEW_PROCESS_GROUP : 0);
        N.PROCESS_INFORMATION pi;
        var sb = new StringBuilder(cmd, 32768);
        if (!N.CreateProcessW(app, sb, IntPtr.Zero, IntPtr.Zero, false, flags, IntPtr.Zero, null, ref si, out pi))
            throw new Exception("CreateProcessW err=" + Marshal.GetLastWin32Error());
        long t0 = Stopwatch.GetTimestamp();
        if (delayUs > 0) { long until = t0 + (long)(delayUs * (Stopwatch.Frequency / 1e6)); while (Stopwatch.GetTimestamp() < until) { } }
        if (withJob && !N.AssignProcessToJobObject(s.Job.H, pi.hProcess)) s.E("AssignProcessToJobObject FAILED " + Marshal.GetLastWin32Error());
        s.AssignWindowUs = (Stopwatch.GetTimestamp() - t0) * 1e6 / Stopwatch.Frequency;
        if (suspended) N.ResumeThread(pi.hThread);
        N.DeleteProcThreadAttributeList(list); Marshal.FreeHGlobal(list);
        s.HProc = pi.hProcess; s.HThread = pi.hThread; s.Pid = pi.dwProcessId;
        s.E("CreateProcessW ok pid=" + s.Pid + " suspended=" + suspended + " assignWindowUs=" + s.AssignWindowUs.ToString("F1"));
        return s;
    }

    void ReadLoop()
    {
        var fs = new FileStream(new SafeFileHandle(OutR, true), FileAccess.Read, 1, false);
        var buf = new byte[65536];
        try
        {
            while (true)
            {
                int n = fs.Read(buf, 0, buf.Length);
                if (n <= 0) break;
                lock (Lock) { Out.Write(buf, 0, n); }
                E("read " + n + " bytes: " + Esc(buf, 0, n, 400));
                if (RespondMode != "none") Respond();
            }
        }
        catch (Exception ex) { E("reader ended: " + ex.GetType().Name + " " + ex.Message); }
        ReaderDone = true; E("reader EOF");
    }

    void Respond()
    {
        byte[] all; lock (Lock) all = Out.ToArray();
        string s = Encoding.GetEncoding(28591).GetString(all); // latin1, byte-preserving
        while (true)
        {
            int best = -1; string reply = null; int len = 0;
            var pats = new List<KeyValuePair<string, string>>();
            pats.Add(new KeyValuePair<string, string>("\x1b[6n", "\x1b[1;1R"));
            if (RespondMode == "all")
            {
                pats.Add(new KeyValuePair<string, string>("\x1b[c", "\x1b[?62;22c"));
                pats.Add(new KeyValuePair<string, string>("\x1b[>c", "\x1b[>0;10;1c"));
                pats.Add(new KeyValuePair<string, string>("\x1b[5n", "\x1b[0n"));
                pats.Add(new KeyValuePair<string, string>("\x1b]10;?\x1b\\", "\x1b]10;rgb:cccc/cccc/cccc\x1b\\"));
                pats.Add(new KeyValuePair<string, string>("\x1b]11;?\x07", "\x1b]11;rgb:1111/1111/1111\x07"));
                pats.Add(new KeyValuePair<string, string>("\x1b]7501;?\x1b\\", "\x1b]7501;?:states=idle,working:kinds=permission\x1b\\"));
            }
            foreach (var kv in pats) { int i = s.IndexOf(kv.Key, scanPos, StringComparison.Ordinal); if (i >= 0 && (best < 0 || i < best)) { best = i; reply = kv.Value; len = kv.Key.Length; } }
            if (best < 0) break;
            scanPos = best + len;
            Write(Encoding.GetEncoding(28591).GetBytes(reply), "auto-reply");
        }
    }

    public void Write(byte[] b, string why)
    {
        try { InStream.Write(b, 0, b.Length); InStream.Flush(); E("wrote " + why + ": " + Esc(b, 0, b.Length, 200)); }
        catch (Exception ex) { E("write FAILED " + why + ": " + ex.Message); }
    }

    public string OutText() { lock (Lock) return Encoding.GetEncoding(28591).GetString(Out.ToArray()); }

    public void Close()
    {
        // ClosePseudoConsole may block until the output pipe is drained on older builds: keep the reader running.
        var t = new Thread(() => { N.ClosePseudoConsole(Hpc); E("ClosePseudoConsole returned"); }); t.Start();
        if (!t.Join(5000)) E("ClosePseudoConsole BLOCKED >5s");
        for (int i = 0; i < 100 && !ReaderDone; i++) Thread.Sleep(20);
    }

    public static string Esc(byte[] b, int off, int n, int max)
    {
        var sb = new StringBuilder();
        for (int i = off; i < off + n; i++)
        {
            byte x = b[i];
            if (x == 0x1b) sb.Append("\\e"); else if (x == 7) sb.Append("\\a"); else if (x == 13) sb.Append("\\r"); else if (x == 10) sb.Append("\\n");
            else if (x < 0x20 || x >= 0x7f) sb.AppendFormat("\\x{0:x2}", x); else sb.Append((char)x);
            if (sb.Length > max) { sb.Append("...(" + n + "B)"); break; }
        }
        return sb.ToString();
    }
}

static class Program
{
    static byte[] Hex(string h) { var b = new byte[h.Length / 2]; for (int i = 0; i < b.Length; i++) b[i] = Convert.ToByte(h.Substring(i * 2, 2), 16); return b; }

    static int Main(string[] a)
    {
        if (a.Length == 0) { Console.Error.WriteLine("modes: capture | ctrl | race | intree"); return 2; }
        var o = new Dictionary<string, List<string>>();
        for (int i = 1; i < a.Length; i++)
        {
            if (!a[i].StartsWith("--")) continue;
            string k = a[i].Substring(2); string v = (i + 1 < a.Length && !a[i + 1].StartsWith("--")) ? a[++i] : "1";
            if (!o.ContainsKey(k)) o[k] = new List<string>(); o[k].Add(v);
        }
        Func<string, string, string> G = (k, d) => o.ContainsKey(k) ? o[k][0] : d;
        switch (a[0])
        {
            case "capture": return Capture(o, G);
            case "ctrl": return Ctrl(G);
            case "race": return Race(G);
            case "intree":
                foreach (var p in Proc.Descendants(int.Parse(G("pid", "0")))) Console.WriteLine(p.th32ProcessID + " " + p.szExeFile + " ppid=" + p.th32ParentProcessID);
                return 0;
        }
        return 2;
    }

    static int Capture(Dictionary<string, List<string>> o, Func<string, string, string> G)
    {
        if (o.ContainsKey("conpty-dll")) Console.WriteLine("using sideloaded " + N.UseConptyDll(G("conpty-dll", "")));
        if (o.ContainsKey("clear-ctrl-ignore")) Console.WriteLine("SetConsoleCtrlHandler(NULL,FALSE)=" + N.SetConsoleCtrlHandler(IntPtr.Zero, false));
        string cmdLine = o.ContainsKey("cmd-file") ? File.ReadAllText(G("cmd-file", ""), Encoding.UTF8).TrimEnd('\r', '\n') : G("cmd", "cmd.exe /c echo hi");
        var s = Session.Start(G("app", null), cmdLine, uint.Parse(G("flags", "7")), short.Parse(G("cols", "120")), short.Parse(G("rows", "30")),
            o.ContainsKey("suspended"), !o.ContainsKey("no-stdhandles"), o.ContainsKey("new-group"), int.Parse(G("delay-us", "0")), true, G("respond", "cpr"));
        if (o.ContainsKey("pidfile")) File.WriteAllText(G("pidfile", ""), s.Pid.ToString());
        var sendAt = new List<KeyValuePair<int, byte[]>>(); var sendOn = new List<KeyValuePair<string, byte[]>>(); var resizeAt = new List<KeyValuePair<int, string>>();
        if (o.ContainsKey("send-at")) foreach (var x in o["send-at"]) { var p = x.Split('='); sendAt.Add(new KeyValuePair<int, byte[]>(int.Parse(p[0]), Hex(p[1]))); }
        if (o.ContainsKey("send-on")) foreach (var x in o["send-on"]) { int e = x.LastIndexOf('='); sendOn.Add(new KeyValuePair<string, byte[]>(x.Substring(0, e), Hex(x.Substring(e + 1)))); }
        if (o.ContainsKey("resize-at")) foreach (var x in o["resize-at"]) { var p = x.Split('='); resizeAt.Add(new KeyValuePair<int, string>(int.Parse(p[0]), p[1])); }
        int timeout = int.Parse(G("timeout", "15000")); int killAt = int.Parse(G("kill-at", "-1"));
        var start = s.Sw.Elapsed.TotalMilliseconds; bool exited = false; uint code = 0;
        while (true)
        {
            double t = s.Sw.Elapsed.TotalMilliseconds - start;
            for (int i = sendAt.Count - 1; i >= 0; i--) if (t >= sendAt[i].Key) { s.Write(sendAt[i].Value, "send-at"); sendAt.RemoveAt(i); }
            if (sendOn.Count > 0) { string txt = s.OutText(); for (int i = sendOn.Count - 1; i >= 0; i--) if (txt.Contains(sendOn[i].Key)) { s.Write(sendOn[i].Value, "send-on " + sendOn[i].Key); sendOn.RemoveAt(i); } }
            for (int i = resizeAt.Count - 1; i >= 0; i--) if (t >= resizeAt[i].Key) { var cr = resizeAt[i].Value.Split('x'); var c = new N.COORD(); c.X = short.Parse(cr[0]); c.Y = short.Parse(cr[1]); s.E("ResizePseudoConsole " + resizeAt[i].Value + " hr=" + N.ResizePseudoConsole(s.Hpc, c)); resizeAt.RemoveAt(i); }
            if (killAt >= 0 && t >= killAt)
            {
                var before = Proc.Descendants(s.Pid); var sbB = new StringBuilder(); foreach (var p in before) sbB.Append(p.szExeFile + ":" + p.th32ProcessID + " ");
                s.E("descendants before kill (pid " + s.Pid + "): " + sbB);
                s.E("TerminateJobObject=" + N.TerminateJobObject(s.Job.H, 1)); killAt = -1;
                Thread.Sleep(300);
                int alive = 0; var sbA = new StringBuilder();
                foreach (var p in before) { IntPtr h = N.OpenProcess(0x101000, false, p.th32ProcessID); if (h != IntPtr.Zero) { uint ec; N.GetExitCodeProcess(h, out ec); if (ec == 259) { alive++; sbA.Append(p.szExeFile + ":" + p.th32ProcessID + " "); } N.CloseHandle(h); } }
                s.E("after TerminateJobObject: still alive = " + alive + " " + sbA);
            }
            if (N.WaitForSingleObject(s.HProc, 10) == 0) { N.GetExitCodeProcess(s.HProc, out code); exited = true; s.E("child exited code=" + code + " (0x" + code.ToString("x") + ")"); break; }
            if (t > timeout) { s.E("TIMEOUT -> TerminateJobObject"); N.TerminateJobObject(s.Job.H, 1); }
        }
        Thread.Sleep(300);
        foreach (var m in s.Job.Drain(500)) s.E("job msg " + m);
        s.Close();
        string outp = G("out", null);
        if (outp != null) { lock (s.Lock) File.WriteAllBytes(outp, s.Out.ToArray()); File.WriteAllText(outp + ".events.txt", s.Ev.ToString()); }
        Console.Write(s.Ev.ToString());
        byte[] all; lock (s.Lock) all = s.Out.ToArray();
        Console.WriteLine("=== full output (" + all.Length + " bytes) ===");
        Console.WriteLine(Session.Esc(all, 0, all.Length, 100000));
        N.CloseHandle(s.Job.H);
        return exited ? 0 : 1;
    }

    static N.HandlerRoutine Keep = delegate(uint t) { return true; };
    static int Ctrl(Func<string, string, string> G)
    {
        int pid = int.Parse(G("pid", "0")); uint ev = G("event", "break") == "c" ? 0u : 1u; uint group = uint.Parse(G("group", "0"));
        string logp = G("log", null); var sb = new StringBuilder();
        sb.AppendLine("own console window before: " + N.GetConsoleWindow());
        sb.AppendLine("FreeConsole=" + N.FreeConsole() + " err=" + Marshal.GetLastWin32Error());
        bool att = N.AttachConsole(pid); sb.AppendLine("AttachConsole(" + pid + ")=" + att + " err=" + Marshal.GetLastWin32Error());
        if (att)
        {
            var lst = new uint[64]; uint n = N.GetConsoleProcessList(lst, 64); var l = new StringBuilder(); for (int i = 0; i < n && i < 64; i++) l.Append(lst[i] + " ");
            sb.AppendLine("GetConsoleProcessList=" + n + " [" + l + "] consoleWindow=" + N.GetConsoleWindow());
            sb.AppendLine("SetConsoleCtrlHandler(NULL,TRUE)=" + N.SetConsoleCtrlHandler(IntPtr.Zero, true));
            // NULL,TRUE only ignores CTRL_C. CTRL_BREAK would kill this helper (observed): install a handler that swallows everything.
            if (G("self-handler", "1") == "1") sb.AppendLine("SetConsoleCtrlHandler(swallowAll,TRUE)=" + N.SetConsoleCtrlHandler(Keep, true));
            if (logp != null) File.WriteAllText(logp, sb.ToString());
            bool g = N.GenerateConsoleCtrlEvent(ev, group); sb.AppendLine("GenerateConsoleCtrlEvent(" + (ev == 0 ? "CTRL_C" : "CTRL_BREAK") + "," + group + ")=" + g + " err=" + Marshal.GetLastWin32Error());
            Thread.Sleep(200);
            sb.AppendLine("FreeConsole=" + N.FreeConsole());
        }
        if (logp != null) File.WriteAllText(logp, sb.ToString());
        return att ? 0 : 1;
    }

    static int Race(Func<string, string, string> G)
    {
        int n = int.Parse(G("n", "200")); bool susp = G("mode", "post") == "suspended"; int delay = int.Parse(G("delay-us", "0"));
        string cmd = G("cmd", "C:\\Windows\\System32\\cmd.exe /d /c C:\\Windows\\System32\\ping.exe -n 2 127.0.0.1"); int settle = int.Parse(G("settle", "150")); uint flags = uint.Parse(G("flags", "7"));
        int escaped = 0, launches = 0, noGrandchild = 0; double maxWin = 0, sumWin = 0;
        for (int i = 0; i < n; i++)
        {
            var s = Session.Start(null, cmd, flags, 80, 25, susp, true, false, delay, true, "cpr");
            launches++; sumWin += s.AssignWindowUs; maxWin = Math.Max(maxWin, s.AssignWindowUs);
            Thread.Sleep(settle);
            var kids = Proc.Descendants(s.Pid); bool any = false;
            foreach (var p in kids)
            {
                if (p.szExeFile.ToLowerInvariant() != "ping.exe") continue; any = true;
                IntPtr h = N.OpenProcess(0x1000 | 0x0001, false, p.th32ProcessID); bool inJob;
                if (h != IntPtr.Zero) { N.IsProcessInJob(h, s.Job.H, out inJob); if (!inJob) { escaped++; N.TerminateProcess(h, 9); } N.CloseHandle(h); }
            }
            if (!any) noGrandchild++;
            N.TerminateJobObject(s.Job.H, 1); s.Close(); N.CloseHandle(s.Job.H); N.CloseHandle(s.HProc); N.CloseHandle(s.HThread);
        }
        Console.WriteLine("mode=" + (susp ? "suspended" : "post") + " flags=" + flags + " settleMs=" + settle + " delayUs=" + delay + " launches=" + launches + " escapedGrandchildren=" + escaped + " launchesWithoutGrandchildSeen=" + noGrandchild + " assignWindowUs avg=" + (sumWin / launches).ToString("F1") + " max=" + maxWin.ToString("F1"));
        return 0;
    }
}
