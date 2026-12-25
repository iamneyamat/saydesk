# Isolated Windows ink surface. No screen bitmap, files or input hooks.
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName PresentationFramework, PresentationCore, WindowsBase
$window = New-Object Windows.Window
$window.Title = 'SayDesk screen pen'
$window.WindowStyle = 'None'
$window.ResizeMode = 'NoResize'
$window.AllowsTransparency = $true
$window.Background = '#01000000'
$window.ShowInTaskbar = $false
$window.Topmost = $true
$window.WindowStartupLocation = 'Manual'
$window.Left = [Windows.SystemParameters]::VirtualScreenLeft
$window.Top = [Windows.SystemParameters]::VirtualScreenTop
$window.Width = [Windows.SystemParameters]::VirtualScreenWidth
$window.Height = [Windows.SystemParameters]::VirtualScreenHeight
$grid = New-Object Windows.Controls.Grid
$window.Content = $grid
$ink = New-Object Windows.Controls.InkCanvas
$ink.Background = 'Transparent'
$ink.DefaultDrawingAttributes.FitToCurve = $true
$ink.DefaultDrawingAttributes.IgnorePressure = $true
$ink.DefaultDrawingAttributes.Width = 5
$ink.DefaultDrawingAttributes.Height = 5
$ink.DefaultDrawingAttributes.Color = '#FF375F'
[void]$grid.Children.Add($ink)
$panel = New-Object Windows.Controls.StackPanel
$panel.Orientation = 'Horizontal'
$tray = New-Object Windows.Controls.Border
$box = New-Object Windows.Controls.Viewbox
$box.StretchDirection = 'DownOnly'
$box.Child = $panel
$tray.Child = $box
$tray.CornerRadius = 16
$tray.Padding = '8,6,8,6'
$tray.Background = '#F8121521'
$tray.BorderBrush = '#65677C'
$tray.BorderThickness = 1
$tray.HorizontalAlignment = 'Left'
$tray.VerticalAlignment = 'Top'
[void]$grid.Children.Add($tray)
function Add-InkButton($name,$fill,$action) {
    $button = New-Object Windows.Controls.Button
    $button.Content = $name
    $button.ToolTip = $name
    $button.Background = $fill
    $button.Foreground = 'White'
    $button.BorderThickness = 0
    $button.Padding = '11,7,11,7'
    $button.Margin = 2
    $button.FontFamily = 'Segoe UI'
    $button.FontSize = 14
    $button.Cursor = 'Hand'
    $button.Add_Click($action)
    [void]$panel.Children.Add($button)
}
function Select-Ink($colour) {
    $ink.EditingMode = 'Ink'
    $ink.DefaultDrawingAttributes.Color = $colour
    $ink.DefaultDrawingAttributes.IsHighlighter = $false
    $ink.DefaultDrawingAttributes.Width = 5
    $ink.DefaultDrawingAttributes.Height = 5
}
function Undo-Ink {
    if ($ink.Strokes.Count) { $ink.Strokes.RemoveAt($ink.Strokes.Count - 1) }
}
$edge = @{bottom=$false}
function Place-InkTray {
    $area = [Windows.SystemParameters]::WorkArea
    if ($env:SAYDESK_INK_TEST) { $area = [Windows.Rect]::new($window.Left, $window.Top, 800, 500) }
    $x = $area.Left - $window.Left + [Math]::Max(0, ($area.Width - $tray.ActualWidth) / 2)
    $y = if ($edge.bottom) { $area.Bottom - $window.Top - $tray.ActualHeight - 18 } else { $area.Top - $window.Top + 18 }
    $tray.Margin = [Windows.Thickness]::new($x, $y, 0, 0)
}
Add-InkButton 'Red' '#BD1C45' { Select-Ink '#FF375F' }
Add-InkButton 'Blue' '#2657C5' { Select-Ink '#2979FF' }
Add-InkButton 'Highlight' '#63552F' {
    Select-Ink '#FFE442'
    $ink.DefaultDrawingAttributes.IsHighlighter = $true
    $ink.DefaultDrawingAttributes.Width = 22
    $ink.DefaultDrawingAttributes.Height = 16
}
Add-InkButton 'Eraser' '#30344A' { $ink.EditingMode = 'EraseByPoint' }
Add-InkButton 'Undo' '#30344A' { Undo-Ink }
Add-InkButton 'Clear' '#30344A' { $ink.Strokes.Clear() }
Add-InkButton 'Move' '#30344A' { $edge.bottom = !$edge.bottom; Place-InkTray }
Add-InkButton 'Done (Esc)' '#6647D6' { $window.Close() }
$window.Add_Loaded({ Place-InkTray; [void]$ink.Focus() })
$window.Add_PreviewKeyDown({
    param($sender,$e)
    if ($e.Key -eq 'Escape') { $e.Handled = $true; $window.Close() }
    if ($e.Key -eq 'Z' -and [Windows.Input.Keyboard]::Modifiers -eq 'Control') { $e.Handled = $true; Undo-Ink }
})
if ($env:SAYDESK_INK_TEST) {
    # Exercise the real controls and renderer in memory, without showing a desktop overlay.
    $window.Width = 800
    $window.Height = 500
    $grid.Measure([Windows.Size]::new(800,500))
    $grid.Arrange([Windows.Rect]::new(0,0,800,500))
    $grid.UpdateLayout()
    Place-InkTray
    $grid.UpdateLayout()
    if ($tray.ActualWidth -lt $panel.DesiredSize.Width -or ($tray.ActualWidth + $tray.Margin.Left) -gt 800) { throw 'Toolbar clipped' }
    function Press-Ink($i) {
        $panel.Children[$i].RaiseEvent([Windows.RoutedEventArgs]::new([Windows.Controls.Button]::ClickEvent))
    }
    function Draw-Ink($y) {
        $points = New-Object Windows.Input.StylusPointCollection
        for ($i = 0; $i -lt 120; $i++) {
            $points.Add([Windows.Input.StylusPoint]::new((100+$i*4), ($y + 25*[math]::Sin($i/12))))
        }
        $stroke = [Windows.Ink.Stroke]::new($points,$ink.DefaultDrawingAttributes.Clone())
        $ink.Strokes.Add($stroke)
    }
    Draw-Ink 150
    Press-Ink 1
    Draw-Ink 220
    Press-Ink 2
    Draw-Ink 290
    if ($ink.Strokes.Count -ne 3 -or !$ink.Strokes[2].DrawingAttributes.IsHighlighter) {throw 'Stroke test'}
    $grid.UpdateLayout()
    $target = [Windows.Media.Imaging.RenderTargetBitmap]::new(800,500,96,96,[Windows.Media.PixelFormats]::Pbgra32)
    $target.Render($grid)
    $encoder = New-Object Windows.Media.Imaging.PngBitmapEncoder
    $encoder.Frames.Add([Windows.Media.Imaging.BitmapFrame]::Create($target))
    $file = [IO.File]::Create($env:SAYDESK_INK_TEST)
    try { $encoder.Save($file) } finally { $file.Dispose() }
    Press-Ink 3
    if ($ink.EditingMode -ne 'EraseByPoint') {throw 'Eraser test'}
    Press-Ink 4
    if ($ink.Strokes.Count -ne 2) {throw 'Undo test'}
    Press-Ink 5
    Press-Ink 6
    if ($ink.Strokes.Count -ne 0 -or !$edge.bottom) {throw 'Clear or move test'}
    Press-Ink 0
    if ($ink.EditingMode -ne 'Ink') {throw 'Pen test'}
    Press-Ink 7
    Write-Output 'PASS two pens, highlighter, eraser mode, undo, clear, move, exit'
    return
}
$owner = [Diagnostics.Process]::GetProcessById([int]$env:SAYDESK_INK_OWNER)
$timer = New-Object Windows.Threading.DispatcherTimer
$timer.Interval = [TimeSpan]::FromMilliseconds(600)
$timer.Add_Tick({ if ($owner.HasExited) { $window.Close() } })
$timer.Start()
try { [void]$window.ShowDialog() } finally { $timer.Stop() }
