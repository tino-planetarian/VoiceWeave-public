# Which apps let us read back a dictated text after the user corrected a word in it?
# (Research for suggesting corrected words for the dictionary; not part of the app.)
#
# Run it, then in each app: click the text box, press Ctrl+V, change the katakana name to
# "Claude", wait for the two beeps. Do not send. Press Enter in this window to finish.
#
# It reads only the focused text box (and, if that gives nothing, up to 4 elements around
# it), looks for the test sentence and forgets the rest. Password boxes are never read.
# Printed and saved: app name, kind of box, yes/no, times. Never any text.
param([long]$Handle = 0, [int]$Seconds = 900, [string]$Result = (Join-Path $PSScriptRoot 'edit-readback-result.txt'))
$ErrorActionPreference = 'Stop'
# The same Windows interface as the app (IUIAutomation), not .NET's older one, which does
# not see plain text boxes from PowerShell. Its .NET description is made from the DLL.
Add-Type @"
using System; using System.Reflection; using System.Reflection.Emit; using System.Runtime.InteropServices;
public class EditProbeTypes : ITypeLibImporterNotifySink {
  [DllImport("oleaut32.dll", CharSet = CharSet.Unicode, PreserveSig = false)]
  static extern void LoadTypeLibEx(string file, int kind, [MarshalAs(UnmanagedType.Interface)] out object lib);
  public void ReportEvent(ImporterEventKind kind, int code, string message) { }
  public Assembly ResolveRef(object lib) { return null; }
  public static void Save(string folder) {
    object lib; LoadTypeLibEx("UIAutomationCore.dll", 2, out lib);
    Environment.CurrentDirectory = folder;
    new TypeLibConverter().ConvertTypeLibToAssembly(lib, "EditProbeUia.dll", 0, new EditProbeTypes(), null, null, "Uia", null).Save("EditProbeUia.dll");
  }
}
"@
$folder = Join-Path ([IO.Path]::GetTempPath()) ('edit-probe-' + [guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory $folder | Out-Null
[EditProbeTypes]::Save($folder)
$uia = Join-Path $folder 'EditProbeUia.dll'
[void][Reflection.Assembly]::LoadFrom($uia)
Add-Type -ReferencedAssemblies $uia @"
using System; using System.Collections.Generic; using Uia;
public class EditProbeNode {
  static IUIAutomation automation = (IUIAutomation)new CUIAutomation();
  IUIAutomationElement element;
  public static EditProbeNode Focused() { return Of(automation.GetFocusedElement()); }
  public static EditProbeNode Window(long handle) { return Of(automation.ElementFromHandle((IntPtr)handle)); }
  static EditProbeNode Of(IUIAutomationElement e) { return e == null ? null : new EditProbeNode { element = e }; }
  public EditProbeNode Parent() { return Of(automation.ControlViewWalker.GetParentElement(element)); }
  public int Process { get { return element.CurrentProcessId; } }
  public int Kind { get { return element.CurrentControlType; } }
  // Way, text, way, text. A password box (or one that may be) is never read.
  public string[] Read() {
    var found = new List<string>();
    if (element.CurrentIsPassword != 0) return found.ToArray();
    var value = element.GetCurrentPattern(10002) as IUIAutomationValuePattern;
    if (value != null) { found.Add("Value"); found.Add(value.CurrentValue ?? ""); }
    var text = element.GetCurrentPattern(10014) as IUIAutomationTextPattern;
    if (text != null) { found.Add("Text"); found.Add(text.DocumentRange.GetText(50000) ?? ""); }
    return found.ToArray();
  }
}
"@
$kinds = @{ 50004 = 'Edit'; 50030 = 'Document'; 50026 = 'Group'; 50033 = 'Pane'; 50032 = 'Window'; 50025 = 'Custom'; 50020 = 'Text' }
$before = '今日は'; $wrong = 'クロード'; $right = 'Claude'; $after = 'の使い方を確認します'
$find = [regex]($before + '([^\r\n]{0,20}?)' + $after)

# What stands between the unchanged parts of the test sentence; $null when not there.
function Find-Middle([string]$text) {
    $match = $find.Match($text)
    if ($match.Success) { return $match.Groups[1].Value.Trim() }
    return $null
}
$apps = [ordered]@{}
if (-not $Handle) { Set-Clipboard -Value ($before + $wrong + $after + '。') }
Write-Host ''
Write-Host '試し書きの文をクリップボードに入れました。アプリごとに次を行ってください。'
Write-Host '  1. 入力欄をクリックして Ctrl+V で貼り付け → 「ピッ」と1回鳴れば読めています'
Write-Host '  2. カタカナの名前を「Claude」に直す       → 「ピピッ」と2回鳴れば直しも分かっています'
Write-Host '  鳴らなければ10秒ほど待って次のアプリへ。送信はしないで、終わったら文を消してください。'
Write-Host '全部終わったら、この画面をクリックして Enter を押します。'
Write-Host ''
$end = (Get-Date).AddSeconds($Seconds)
while ((Get-Date) -lt $end) {
    try { if ([Console]::KeyAvailable -and [Console]::ReadKey($true).Key -eq 'Enter') { break } } catch { }
    Start-Sleep -Milliseconds 400
    try {
        $clock = [Diagnostics.Stopwatch]::StartNew()
        $element = if ($Handle) { [EditProbeNode]::Window($Handle) } else { [EditProbeNode]::Focused() }
        if ($null -eq $element) { continue }
        $name = (Get-Process -Id $element.Process).ProcessName
        if (-not $apps.Contains($name)) {
            $apps[$name] = @{ Kind = ''; Ways = ''; Read = $false; Fixed = $false; Where = ''; Way = ''; Times = @(); Last = ''; Since = Get-Date }
        }
        $app = $apps[$name]
        $middle = $null; $level = 0
        for (; $level -le 4 -and $null -ne $element; $level++) {
            $ways = @($element.Read())
            if ($level -eq 0 -and -not $app.Read) {
                $app.Kind = if ($kinds[$element.Kind]) { $kinds[$element.Kind] } else { $element.Kind }
                $app.Ways = @(for ($i = 0; $i -lt $ways.Count; $i += 2) { $ways[$i] }) -join '+'
            }
            for ($i = 0; $i -lt $ways.Count; $i += 2) {
                $middle = Find-Middle $ways[$i + 1]
                if ($null -ne $middle) { $way = $ways[$i]; break }
            }
            if ($null -ne $middle) { break }
            $element = $element.Parent()
        }
        if ($null -eq $middle) { continue }
        $app.Times += $clock.ElapsedMilliseconds
        $app.Where = if ($level) { "周りの要素($level)" } else { '入力欄' }
        $app.Way = $way
        if (-not $app.Read) { $app.Read = $true; Write-Host "$name : 読めました"; [Console]::Beep(900, 150) }
        # Settled: the same for 1.2 seconds, so not in the middle of typing or conversion.
        if ($middle -ne $app.Last) { $app.Last = $middle; $app.Since = Get-Date }
        elseif (-not $app.Fixed -and $middle -ceq $right -and ((Get-Date) - $app.Since).TotalSeconds -ge 1.2) {
            $app.Fixed = $true; Write-Host "$name : 直した言葉も分かりました"; [Console]::Beep(1200, 120); [Console]::Beep(1200, 120)
        }
    } catch { }   # The element went away or did not answer: try again next time.
}
$lines = foreach ($name in $apps.Keys) {
    $app = $apps[$name]; $sorted = @($app.Times | Sort-Object)
    $time = if ($sorted.Count) { "{0}ms(最大{1}ms)" -f $sorted[[int][math]::Floor($sorted.Count / 2)], $sorted[-1] } else { '-' }
    '{0} | 読めた:{1} | 直しが分かった:{2} | 場所:{3} {4} | 欄の種類:{5} [{6}] | 時間:{7}' -f $name,
        $(if ($app.Read) { 'はい' } else { 'いいえ' }), $(if ($app.Fixed) { 'はい' } else { 'いいえ' }), $app.Where, $app.Way, $app.Kind, $app.Ways, $time
}
Write-Host ''; $lines | ForEach-Object { Write-Host $_ }
$lines | Out-File -FilePath $Result -Encoding utf8
Write-Host "`n終わりました。結果はこの画面とファイルに残っています(文章は保存していません)。"
