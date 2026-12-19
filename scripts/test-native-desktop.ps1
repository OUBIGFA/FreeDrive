param([string]$Executable, [string]$Components)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
if (!$Executable) { $Executable = Join-Path $root 'output/target/debug/freedrive.exe' }
if (!$Components) { $Components = Join-Path $root 'output/target/debug/components' }
$run = Join-Path $root ('output/desktop-test/' + (Get-Date -Format 'yyyyMMdd-HHmmss'))
New-Item -ItemType Directory -Path $run -Force | Out-Null
$profile = Join-Path $run 'profile'
New-Item -ItemType Directory -Path $profile -Force | Out-Null
'{"settings":{"closeToTray":false}}' | Set-Content -LiteralPath (Join-Path $profile 'config.json') -Encoding utf8NoBOM
Add-Type -TypeDefinition @'
using System;
using System.Text;
using System.Diagnostics;
using System.Runtime.InteropServices;
using System.ComponentModel;
public sealed class FreeDriveDesktopProbe : IDisposable {
 [StructLayout(LayoutKind.Sequential,CharSet=CharSet.Unicode)] struct SI {public int cb;public string reserved,desktop,title;public int x,y,w,h,cx,cy,fill,flags;public short show,size;public IntPtr bytes,input,output,error;}
 [StructLayout(LayoutKind.Sequential)] struct PI {public IntPtr process,thread;public int pid,tid;}
 delegate bool EnumWindow(IntPtr h,IntPtr p);
 [DllImport("user32.dll",CharSet=CharSet.Unicode,SetLastError=true)] static extern IntPtr CreateDesktopW(string n,IntPtr d,IntPtr m,uint f,uint a,IntPtr s);
 [DllImport("user32.dll")] static extern bool CloseDesktop(IntPtr h);
 [DllImport("user32.dll")] static extern bool EnumDesktopWindows(IntPtr d,EnumWindow c,IntPtr p);
 [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr h,out uint p);
 [DllImport("user32.dll",CharSet=CharSet.Unicode)] static extern int GetWindowText(IntPtr h,StringBuilder t,int n);
 [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr h);
 [DllImport("user32.dll")] static extern bool PostMessage(IntPtr h,uint m,IntPtr w,IntPtr l);
 [DllImport("kernel32.dll",CharSet=CharSet.Unicode,SetLastError=true)] static extern bool CreateProcessW(string e,StringBuilder c,IntPtr pa,IntPtr ta,bool i,uint f,IntPtr env,string dir,ref SI si,out PI pi);
 [DllImport("kernel32.dll")] static extern bool CloseHandle(IntPtr h);
 IntPtr desktop; string name; public Process Child; public IntPtr Window;
 public FreeDriveDesktopProbe(){name="FreeDrive-Test-"+Guid.NewGuid().ToString("N");desktop=CreateDesktopW(name,IntPtr.Zero,IntPtr.Zero,0,0xc3,IntPtr.Zero);if(desktop==IntPtr.Zero)throw new Win32Exception();}
 public Process Start(string exe,string args){var si=new SI{cb=Marshal.SizeOf<SI>(),desktop=name};PI pi;if(!CreateProcessW(exe,new StringBuilder("\""+exe+"\" "+args),IntPtr.Zero,IntPtr.Zero,false,0,IntPtr.Zero,System.IO.Path.GetDirectoryName(exe),ref si,out pi))throw new Win32Exception();try{var p=Process.GetProcessById(pi.pid);var h=p.Handle;return p;}finally{CloseHandle(pi.process);CloseHandle(pi.thread);}}
 public void Launch(string exe,string args){Child=Start(exe,args);var timer=Stopwatch.StartNew();while(timer.ElapsedMilliseconds<15000){if(Child.HasExited)throw new Exception("FreeDrive exited before window creation");EnumDesktopWindows(desktop,(h,p)=>{uint id;GetWindowThreadProcessId(h,out id);var title=new StringBuilder(256);GetWindowText(h,title,256);if(id==Child.Id&&IsWindowVisible(h)&&title.ToString()=="FreeDrive")Window=h;return true;},IntPtr.Zero);if(Window!=IntPtr.Zero)return;System.Threading.Thread.Sleep(25);}throw new TimeoutException("No FreeDrive window");}
 public void Close(){if(Window!=IntPtr.Zero)PostMessage(Window,0x10,IntPtr.Zero,IntPtr.Zero);if(Child!=null&&!Child.WaitForExit(15000))throw new TimeoutException("FreeDrive did not exit cleanly");if(Child!=null&&Child.ExitCode!=0)throw new Exception("FreeDrive failed: "+Child.ExitCode);}
 public void Dispose(){if(Child!=null){if(!Child.HasExited){Child.Kill();Child.WaitForExit();}Child.Dispose();}if(desktop!=IntPtr.Zero){CloseDesktop(desktop);desktop=IntPtr.Zero;}}
}
'@
$probe = [FreeDriveDesktopProbe]::new()
try {
    $probe.Launch($Executable, ('--data-dir "{0}" --components-dir "{1}"' -f $profile, $Components))
    $driver = (Get-Command agent-desktop).Source
    $capture = Join-Path $PSScriptRoot 'observe-native-desktop.ps1'
    $json = Join-Path $run 'result.json'
    # Both the app and observer are created on the same private desktop; no SwitchDesktop access.
    $shell = (Get-Process -Id $PID).Path
    $observer = $probe.Start($shell, ('-NoProfile -File "{0}" -Driver "{1}" -Window w-{2} -Output "{3}"' -f $capture,$driver,$probe.Window.ToInt64(),$run))
    if (!$observer.WaitForExit(55000)) { $observer.Kill(); throw 'Private desktop observation timed out' }
    if (!(Test-Path -LiteralPath $json)) { throw 'Private desktop observer did not produce a snapshot' }
    $result = Get-Content -LiteralPath $json -Raw -Encoding UTF8 | ConvertFrom-Json
    $result | ConvertTo-Json -Depth 30
    $probe.Close()
    if (!$result.ok) { throw 'agent-desktop could not inspect the isolated window; lifecycle check completed' }
    "PASS: isolated native window opened, exposed accessibility, and exited; $run"
} finally {
    $probe.Dispose()
    if(Test-Path -LiteralPath $profile){
        $resolved=(Resolve-Path -LiteralPath $profile).Path
        $allowed=[IO.Path]::GetFullPath($run)+[IO.Path]::DirectorySeparatorChar
        if(!$resolved.StartsWith($allowed,[StringComparison]::OrdinalIgnoreCase)){throw 'Test profile escaped its run directory'}
        Add-Type -AssemblyName Microsoft.VisualBasic
        [Microsoft.VisualBasic.FileIO.FileSystem]::DeleteDirectory($resolved,[Microsoft.VisualBasic.FileIO.UIOption]::OnlyErrorDialogs,[Microsoft.VisualBasic.FileIO.RecycleOption]::SendToRecycleBin,[Microsoft.VisualBasic.FileIO.UICancelOption]::ThrowException)
    }
}
