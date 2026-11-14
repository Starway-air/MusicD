param([string[]]$Pages=@('library','library-list','library-shortcuts','library-actions','settings-sources','settings-lyric-sources'),[string]$Size='820x560',[float]$SidebarWidth=240,[string]$DataDirectory='',[string]$ExecutablePath='')
$ErrorActionPreference='Stop'
$projectRoot=Split-Path -Parent $PSScriptRoot
$acceptanceRoot=if($DataDirectory){$ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($DataDirectory)}else{Join-Path $projectRoot 'target\ui-layout-acceptance'}
$appExecutable=if($ExecutablePath){$ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($ExecutablePath)}else{Join-Path $projectRoot 'target\debug\musicdesk.exe'}
New-Item -ItemType Directory -Path $acceptanceRoot -Force | Out-Null
$previousEnvironment=@{}
foreach($name in @('MUSICDESK_TEST_DATA_DIR','MUSICDESK_TEST_WINDOW_SIZE','MUSICDESK_TEST_SIDEBAR_WIDTH','MUSICDESK_TEST_PAGE')){$previousEnvironment[$name]=[Environment]::GetEnvironmentVariable($name,'Process')}
try {
    $env:MUSICDESK_TEST_DATA_DIR=$acceptanceRoot
    $env:MUSICDESK_TEST_WINDOW_SIZE=$Size
    $env:MUSICDESK_TEST_SIDEBAR_WIDTH=$SidebarWidth.ToString()
    $results=@()
    $lyricViewportReference=$null
    foreach($pageName in $Pages){
        $env:MUSICDESK_TEST_PAGE=$pageName
        foreach($marker in @('layout-bounds.json','open-result.json','interaction-result.json','action-result.json','lyric-workflow-result.json','save-state-result.json')){
            $markerPath=Join-Path $acceptanceRoot $marker
            if(Test-Path -LiteralPath $markerPath){Remove-Item -LiteralPath $markerPath -Force}
        }
        $appProcess=Start-Process -FilePath $appExecutable -PassThru -WindowStyle Hidden
        try {
            $deadline=(Get-Date).AddSeconds(20)
            $bounds=$null
            do {
                Start-Sleep -Milliseconds 500
                $appProcess.Refresh()
                $boundsPath=Join-Path $acceptanceRoot 'layout-bounds.json'
                if(Test-Path -LiteralPath $boundsPath){try{$bounds=Get-Content -LiteralPath $boundsPath -Raw | ConvertFrom-Json}catch{}}
                $needed=if($pageName -like 'library*'){'library-footer'}elseif($pageName -like 'workbench*'){'workbench-root'}elseif($pageName -eq 'settings'){'match-field-grid'}elseif($pageName -in @('candidates','cover-candidates')){'match-dialog'}else{'window'}
                $ready=$null -ne $bounds -and $null -ne $bounds.$needed
            } while(-not $ready -and -not $appProcess.HasExited -and (Get-Date) -lt $deadline)
            Start-Sleep -Milliseconds 1500
            $interaction=$null
            $resultMarker=switch($pageName){'library-shortcuts'{'interaction-result.json'};'library-actions'{'action-result.json'};'open-file'{'open-result.json'};'lyrics-workflows'{'lyric-workflow-result.json'};'tags-save'{'save-state-result.json'};default{$null}}
            if($resultMarker){
                $resultPath=Join-Path $acceptanceRoot $resultMarker
                $deadline=(Get-Date).AddSeconds(12)
                while(-not(Test-Path -LiteralPath $resultPath) -and -not $appProcess.HasExited -and (Get-Date) -lt $deadline){Start-Sleep -Milliseconds 250;$appProcess.Refresh()}
                if(-not(Test-Path -LiteralPath $resultPath)){throw "Missing completed interaction check: $pageName/$resultMarker"}
                $interaction=Get-Content -LiteralPath $resultPath -Raw | ConvertFrom-Json
                if($pageName -eq 'open-file'){if(-not $interaction.success){throw 'Associated file launch failed'};Start-Sleep -Seconds 4}
                elseif(-not $interaction.passed){throw "Interaction check failed: $pageName"}
            }
            $appProcess.Refresh()
            if($appProcess.HasExited){throw "App exited on $pageName with $($appProcess.ExitCode)"}
            $bounds=Get-Content -LiteralPath $boundsPath -Raw | ConvertFrom-Json
            $targets=switch -Wildcard ($pageName){
                'unconfirmed'{@('detail-scroll','detail-footer','download-button')}
                'queue'{@('queue-scroll')}
                'candidates'{@('match-dialog','candidate-list','tag-footer','save-tag-button')}
                'cover-candidates'{@('match-dialog','candidate-list','cover-candidate','tag-footer','save-tag-button')}
                'library-menu'{@('library-list','library-footer','library-context-menu')}
                'settings'{@('match-field-grid')}
                'workbench-editor'{@('workbench-root','workbench-editor-modal','workbench-editor-footer')}
                'library*'{@('library-list','library-footer','library-item')}
                'lyrics*'{@('lyric-workspace','lyric-scroll','lyric-footer')}
                'workbench*'{@('workbench-root','workbench-files-panel','workbench-flow-panel')}
                'tags*'{@('tag-draft','tag-footer','save-tag-button')}
                'draft'{@('tag-draft','tag-footer','save-tag-button')}
                'open-file'{@('queue-scroll')}
                default{@('window')}
            }
            foreach($targetName in $targets){
                $rect=$bounds.$targetName;$window=$bounds.window
                if($null -eq $rect -or $rect.width -le 0 -or $rect.height -le 0 -or $rect.x -lt -1 -or $rect.y -lt -1 -or ($rect.x+$rect.width) -gt ($window.width+1) -or ($rect.y+$rect.height) -gt ($window.height+1)){throw "Out of bounds: $pageName/$targetName $(ConvertTo-Json $rect -Compress)"}
            }
            if($pageName -eq 'workbench-editor'){
                $dialog=$bounds.'workbench-editor-modal';$footer=$bounds.'workbench-editor-footer'
                if($footer.y -lt $dialog.y -or ($footer.y+$footer.height) -gt ($dialog.y+$dialog.height+1)){throw 'Workflow editor footer must stay inside the modal'}
            }
            if($pageName -like 'library*'){
                $item=$bounds.'library-item';$viewport=$bounds.'library-list'
                if(($item.y+$item.height) -gt ($viewport.y+$viewport.height+1)){throw "First music card clipped by footer: $pageName"}
            }
            if($pageName -like 'lyrics*'){
                $viewport=$bounds.'lyric-scroll';$footer=$bounds.'lyric-footer'
                if($viewport.height -lt 80 -or ($viewport.y+$viewport.height) -gt ($footer.y+1)){throw "Lyrics viewport clipped: $pageName"}
                if($null -eq $lyricViewportReference){$lyricViewportReference=$viewport}
                elseif([math]::Abs($viewport.x-$lyricViewportReference.x) -gt 1 -or [math]::Abs($viewport.width-$lyricViewportReference.width) -gt 1){throw "Lyric modes must share the same left edge and width: $pageName"}
                $firstRow=$bounds.'lyric-first-row'
                $listPane=$bounds.'lyric-list-pane'
                if($pageName -eq 'lyrics-wrapped'){
                    foreach($name in @('lyric-first-word','lyric-last-word')){
                        $word=$bounds.$name
                        if($null -eq $word -or $word.height -lt 73 -or $word.y -lt $firstRow.y -or ($word.y+$word.height) -gt ($firstRow.y+$firstRow.height+1)){throw "Timing word outside lyric row: $name"}
                    }
                    $next=$bounds.'lyric-second-row'
                    if($null -ne $next -and $next.y -lt ($firstRow.y+$firstRow.height-1)){throw 'Timing lyric rows overlap'}
                }
                $minimumRow=42
                if($null -ne $listPane -and $listPane.height -lt $minimumRow){throw "Lyric list must show a complete row: $pageName"}
                if($null -ne $firstRow -and $null -ne $listPane -and ([math]::Abs($firstRow.width-$listPane.width) -gt 2 -or [math]::Abs($firstRow.x-$listPane.x) -gt 2)){throw "Lyric row does not fill viewport: $pageName"}
                if($pageName -eq 'lyrics-waveform'){
                    $timeline=$bounds.'lyric-timeline'
                    if($null -eq $timeline -or $timeline.height -le 0 -or ($timeline.y+$timeline.height) -gt $viewport.y){throw 'Timeline overlaps lyric list'}
                }
                if($pageName -eq 'lyrics-calibration'){
                    $dialog=$bounds.'calibration-dialog';if($null -eq $dialog -or $dialog.height -le 0 -or ($dialog.y+$dialog.height) -gt $bounds.window.height){throw 'Calibration dialog outside window'}
                }
                if($pageName -notin @('lyrics-raw','lyrics-confirm','lyrics-preview','lyrics-center','lyrics-calibration')){
                    $controls=$bounds.'lyric-controls'
                    if($null -eq $controls -or $controls.height -le 0 -or ($controls.y+$controls.height) -gt ($footer.y+1)){throw "Lyrics controls clipped: $pageName"}
                }
            }
            if($pageName -in @('tags','draft')){
                $left=$bounds.'editor-cover';$right=$bounds.'editor-identity'
                if([math]::Abs($left.y-$right.y) -gt 2 -or [math]::Abs($left.height-$right.height) -gt 3 -or ($left.x+$left.width) -gt ($right.x+1)){throw 'Cover and identity fields must form two aligned columns'}
                $draft=$bounds.'tag-draft'
                if($left.width -lt (($draft.width-64)/2-2) -or $right.width -lt (($draft.width-64)/2-2)){throw 'Editor columns must use the available width, not shrink to intrinsic content'}
                $footer=$bounds.'tag-footer';$button=$bounds.'save-tag-button'
                if($button.y -lt $footer.y -or ($button.y+$button.height) -gt ($footer.y+$footer.height+1)){throw 'Save button must remain in the fixed footer'}
            }
            if($pageName -like 'settings*'){
                $edges=@($bounds.PSObject.Properties | Where-Object {$_.Name -like 'settings-control:*'} | ForEach-Object {[math]::Round($_.Value.x+$_.Value.width,1)} | Select-Object -Unique)
                if($edges.Count -eq 0 -or (($edges | Measure-Object -Maximum).Maximum-($edges | Measure-Object -Minimum).Minimum) -gt 1){throw "Settings controls not aligned: $edges"}
                $window=$bounds.window
                foreach($property in $bounds.PSObject.Properties | Where-Object {$_.Name -like 'settings-control:*'}) {
                    $control=$property.Value
                    if($control.x -lt 0 -or ($control.x+$control.width) -gt $window.width){throw "Settings control outside viewport: $pageName/$($property.Name)"}
                }
            }
            $record=[pscustomobject]@{page=$pageName;size=$Size;responding=$appProcess.Responding;bounds=$bounds;interaction=$interaction;passed=$true}
            $results+=$record
            Write-Output ([pscustomobject]@{page=$pageName;size=$Size;responding=$appProcess.Responding;interaction=$interaction;passed=$true}|ConvertTo-Json -Compress)
        } finally {
            if(-not $appProcess.HasExited){Stop-Process -Id $appProcess.Id -Force;$null=$appProcess.WaitForExit(10000)}
        }
    }
    $pageSet = $Pages -join '-'
    if ($pageSet.Length -gt 80) {
        $hashBytes = [Security.Cryptography.SHA256]::HashData([Text.Encoding]::UTF8.GetBytes($pageSet))
        $pageSet = 'batch-' + [Convert]::ToHexString($hashBytes).Substring(0, 12).ToLowerInvariant()
    }
    $reportName = "results-$Size-sidebar$SidebarWidth-$pageSet.json"
    $results | ConvertTo-Json -Depth 8 | Set-Content -LiteralPath (Join-Path $acceptanceRoot $reportName) -Encoding utf8
} finally {
    foreach($name in $previousEnvironment.Keys){[Environment]::SetEnvironmentVariable($name,$previousEnvironment[$name],'Process')}
}
