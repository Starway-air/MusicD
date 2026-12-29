param([string[]]$Pages=@('library','library-list','library-shortcuts','library-actions','settings-sources','settings-lyric-sources'),[string]$Size='820x560',[float]$SidebarWidth=240,[string]$DataDirectory='',[string]$ExecutablePath='')
$ErrorActionPreference='Stop'
$projectRoot=Split-Path -Parent $PSScriptRoot
$acceptanceRoot=if($DataDirectory){$ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($DataDirectory)}else{Join-Path $projectRoot 'target\ui-layout-acceptance'}
$appExecutable=if($ExecutablePath){$ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($ExecutablePath)}else{Join-Path $projectRoot 'target\debug\musicdesk.exe'}
New-Item -ItemType Directory -Path $acceptanceRoot -Force | Out-Null
# Probes inside a 1 px border report the content box. Account for it explicitly
# so a shorter widget cannot pass just by sharing the same centre.
function Assert-ControlRow {
    param($Layout, [string]$Page, [int]$Height, [string[]]$Names, [string[]]$Inset=@())
    $center=$null
    foreach($name in $Names) {
        $rect=$Layout.$name
        $expected=if($name -in $Inset){$Height-2}else{$Height}
        if(!$rect -or $rect.width -le 0 -or [math]::Abs($rect.height-$expected) -gt 0.75) {
            throw "Expected $expected px for $Page/$name, got $($rect.height)"
        }
        $cy=$rect.y+$rect.height/2
        if($null -ne $center -and [math]::Abs($cy-$center) -gt 0.75) {
            throw "Controls on $Page are not aligned ($name at $cy, expected $center)"
        }
        if($rect.x -lt -1 -or ($rect.x+$rect.width) -gt ($Layout.window.width+1)) {
            throw "Control outside the viewport on $Page/$name"
        }
        $center=$cy
    }
}
$previousEnvironment=@{}
foreach($name in @('MUSICDESK_TEST_DATA_DIR','MUSICDESK_TEST_WINDOW_SIZE','MUSICDESK_TEST_SIDEBAR_WIDTH','MUSICDESK_TEST_PAGE')){$previousEnvironment[$name]=[Environment]::GetEnvironmentVariable($name,'Process')}
try {
    $env:MUSICDESK_TEST_DATA_DIR=$acceptanceRoot
    $env:MUSICDESK_TEST_WINDOW_SIZE=$Size
    $env:MUSICDESK_TEST_SIDEBAR_WIDTH=$SidebarWidth.ToString()
    $results=@()
    $lyricViewportReference=$null
    $sourcePages=@('settings-tag-sources','settings-lyric-sources','settings-cover-sources','settings-download-sources')
    foreach($pageName in $Pages){
        $env:MUSICDESK_TEST_PAGE=$pageName
        $packagePanel=switch($pageName){'package-import'{'unified-import-panel'};'package-import-preview'{'unified-import-panel'};'package-bulk-export'{'bulk-export-panel'};'package-bulk-export-empty'{'bulk-export-panel'};'package-uninstall'{'pkg-uninstall-panel'};'package-action-warning'{'action-delete-warn-panel'};'package-plugin-warning'{'plugin-delete-warn-panel'}}
        $scrollPanel=if($pageName -eq 'workbench-action-picker'){'action-picker-panel'}else{$packagePanel}
        foreach($marker in @('layout-bounds.json','filter-result.json','open-result.json','interaction-result.json','action-result.json','lyric-workflow-result.json','save-state-result.json','package-dialog-result.json','action-picker-wheel-result.json','dialog-scroll-result.json')){
            $markerPath=Join-Path $acceptanceRoot $marker
            if(Test-Path -LiteralPath $markerPath){Remove-Item -LiteralPath $markerPath -Force}
        }
        # The panic hook appends before the process exits. A hidden error dialog
        # can keep the process alive with bounds from the last successful frame.
        $crashLog=Join-Path $acceptanceRoot 'crash.log'
        $previousCrashSize=if(Test-Path -LiteralPath $crashLog -PathType Leaf){(Get-Item -LiteralPath $crashLog).Length}else{0}
        $appProcess=Start-Process -FilePath $appExecutable -PassThru -WindowStyle Hidden
        try {
            $deadline=(Get-Date).AddSeconds(20)
            $bounds=$null
            do {
                Start-Sleep -Milliseconds 500
                $appProcess.Refresh()
                $boundsPath=Join-Path $acceptanceRoot 'layout-bounds.json'
                if(Test-Path -LiteralPath $boundsPath){try{$bounds=Get-Content -LiteralPath $boundsPath -Raw -Encoding UTF8 | ConvertFrom-Json}catch{}}
                $needed=if($pageName -like 'library*'){'library-footer'}elseif($pageName -like 'workbench*'){'workbench-root'}elseif($pageName -eq 'settings'){'match-field-grid'}elseif($pageName -in @('candidates','cover-candidates')){'match-dialog'}else{'window'}
                $ready=$null -ne $bounds -and $null -ne $bounds.$needed
                if($scrollPanel){$ready=$ready -and $null -ne $bounds."$scrollPanel-footer"}
                if($pageName -eq 'plugin-market'){$ready=$ready -and $null -ne $bounds.'market-install'}
                if($pageName -eq 'package-header-collapsed'){$ready=$ready -and $null -ne $bounds.'open-settings-header'}
                if($pageName -eq 'settings-themes'){
                    $ready=$ready -and $null -ne $bounds.'theme-card-11'
                }elseif($pageName -in $sourcePages){
                    $ready=$ready -and $null -ne $bounds.'source-controls-1'
                }elseif($pageName -eq 'settings-ai-models'){
                    $ready=$ready -and $null -ne $bounds.'ai-key-visibility'
                }elseif($pageName -eq 'settings-plugins'){
                    $ready=$ready -and $null -ne $bounds.'packages-sync'
                }elseif($pageName -like 'settings*'){
                    $ready=$ready -and @($bounds.PSObject.Properties | Where-Object {$_.Name -like 'settings-control:*'}).Count -gt 0
                }
            } while(-not $ready -and -not $appProcess.HasExited -and (Get-Date) -lt $deadline)
            Start-Sleep -Milliseconds 1500
            $interaction=$null
            $resultMarker=switch($pageName){'library-debounce'{'filter-result.json'};'library-shortcuts'{'interaction-result.json'};'library-actions'{'action-result.json'};'open-file'{'open-result.json'};'lyrics-workflows'{'lyric-workflow-result.json'};'tags-save'{'save-state-result.json'};'workbench-action-picker'{'action-picker-wheel-result.json'}
                {$_ -in @('library-folders-scroll','workbench-folders-dialog','match-report-long')}{'dialog-scroll-result.json'}
                default{$null}}
            if($packagePanel){$resultMarker='package-dialog-result.json'}
            if($resultMarker){
                $resultPath=Join-Path $acceptanceRoot $resultMarker
                $deadline=(Get-Date).AddSeconds(12)
                while(-not(Test-Path -LiteralPath $resultPath) -and -not $appProcess.HasExited -and (Get-Date) -lt $deadline){Start-Sleep -Milliseconds 250;$appProcess.Refresh()}
                if(-not(Test-Path -LiteralPath $resultPath)){throw "Missing completed interaction check: $pageName/$resultMarker"}
                $interaction=Get-Content -LiteralPath $resultPath -Raw -Encoding UTF8 | ConvertFrom-Json
                if($pageName -eq 'open-file'){if(-not $interaction.success){throw 'Associated file launch failed'};Start-Sleep -Seconds 4}
                elseif(-not $interaction.passed){throw "Interaction check failed: $pageName"}
            }
            $appProcess.Refresh()
            if($appProcess.HasExited){throw "App exited on $pageName with $($appProcess.ExitCode)"}
            $bounds=Get-Content -LiteralPath $boundsPath -Raw -Encoding UTF8 | ConvertFrom-Json
            $targets=switch -Wildcard ($pageName){
                'unconfirmed'{@('detail-scroll','detail-footer','download-button')}
                'queue'{@('queue-scroll')}
                'audition-stage7'{@('audition-bar','audition-lyrics-slot','audition-close')}
                'candidates'{@('match-dialog','candidate-list','tag-footer','save-tag-button')}
                'cover-candidates'{@('match-dialog','candidate-list','cover-candidate','tag-footer','save-tag-button')}
                'library-menu'{@('library-list','library-footer','library-context-menu')}
                'settings'{@('match-field-grid')}
                'plugin-market'{@('market-browse','market-search','market-install');break}
                'workbench-editor'{@('workbench-root','workbench-editor-modal','workbench-editor-footer','workbench-editor-step-list','workbench-editor-parameter-panel');break}
                'workbench-editor-chat'{@('workbench-root','workbench-chat-toggle','workbench-chat-pane','workbench-chat-history','workbench-chat-footer');break}
                'workbench-actions'{@('workbench-root','workbench-action-library','workbench-action-editor','workbench-action-scroll','workbench-action-footer');break}
                {$_ -in 'workbench-run','workbench-run-path'}{@('workbench-root','workbench-run-dialog','workbench-run-scroll','workbench-run-footer');break}
                {$_ -in 'workbench-catalog','workbench-parameters','workbench-find'}{@('workbench-root','workbench-action-library');break}
                'workbench-action-review'{@('workbench-root','workbench-action-library','workbench-action-import-review');break}
                'workbench-flow-review'{@('workbench-root','workbench-flow-import-review')}
                'workbench-controls'{@('workbench-root','workbench-files-header','workbench-flow-header')}
                'workbench-scroll'{@('workbench-root','workbench-files-panel','workbench-flow-panel','workbench-flow-list','workbench-assets-viewport','workbench-sticky-group')}
                'library-folders-scroll'{@('library-list','library-folders-panel','library-folders-viewport');break}
                'workbench-folders-dialog'{@('workbench-folders-panel','workbench-folders-viewport');break}
                'match-report-long'{@('match-report-panel','match-report-viewport');break}
                'library-folders-dialog'{@('library-list','library-folders-dialog','library-folders-panel')}
                'library-folders-collapsed'{@('library-list','library-folders-dialog','library-folders-panel')}
                'match-report'{@('match-report-dialog','match-report-panel')}
                'library-grouped'{@('library-list','library-footer','library-grouped-track','library-sticky-folder-group');break}
                'library*'{@('library-list','library-footer','library-item')}
                'lyrics*'{@('lyric-workspace','lyric-scroll','lyric-footer')}
                'lyrics-structure'{@('lyric-workspace','lyric-scroll','lyric-footer','ttml-tree-row-content')}
                'workbench*'{@('workbench-root','workbench-files-panel','workbench-flow-panel')}
                'tags*'{@('tag-draft','tag-footer','save-tag-button')}
                'draft'{@('tag-draft','tag-footer','save-tag-button')}
                'open-file'{@('queue-scroll')}
                default{@('window')}
            }
            if($scrollPanel){$targets=@($scrollPanel,"$scrollPanel-header","$scrollPanel-body","$scrollPanel-footer")}
            if($pageName -eq 'package-header-collapsed'){$targets=@('open-settings-header','header-bulk-export','header-unified-import','window-controls')}
            foreach($targetName in $targets){
                $rect=$bounds.$targetName;$window=$bounds.window
                if($null -eq $rect -or $rect.width -le 0 -or $rect.height -le 0 -or $rect.x -lt -1 -or $rect.y -lt -1 -or ($rect.x+$rect.width) -gt ($window.width+1) -or ($rect.y+$rect.height) -gt ($window.height+1)){throw "Out of bounds: $pageName/$targetName $(ConvertTo-Json $rect -Compress)"}
            }
            if($scrollPanel){
                $panel=$bounds.$scrollPanel;$header=$bounds."$scrollPanel-header";$body=$bounds."$scrollPanel-body";$footer=$bounds."$scrollPanel-footer";$content=$bounds."$scrollPanel-content"
                if($body.height -lt 120 -or $header.y -lt $panel.y -or ($header.y+$header.height) -gt ($body.y+1) -or ($body.y+$body.height) -gt ($footer.y+1) -or ($footer.y+$footer.height) -gt ($panel.y+$panel.height+1)){throw "Package dialog header, body or footer clipped: $pageName"}
                if($null -eq $content -or $content.width -le 0 -or ($content.x+$content.width) -gt ($body.x+$body.width+1)){throw "Package dialog content width invalid: $pageName"}
                if($pageName -notin @('package-import','package-bulk-export-empty') -and $content.height -le ($body.height+1)){throw "Long fixture did not overflow its scroll viewport: $pageName"}
                $rowPrefix=switch($pageName){'workbench-action-picker'{'action-picker-row'};'package-import-preview'{'unified-import-row'};'package-bulk-export'{'bulk-export-row'}}
                if($rowPrefix){
                    $cards=@($bounds.PSObject.Properties | Where-Object {$_.Name -like "$rowPrefix-*"} | ForEach-Object {$_.Value})
                    if($cards.Count -ne 48){throw "Expected 48 short and long fixture rows: $pageName ($($cards.Count) measured)"}
                    $first=$cards[0]; $edge=$first.x+$first.width
                    foreach($card in $cards){
                        if([math]::Abs($card.x-$first.x) -gt 1 -or [math]::Abs(($card.x+$card.width)-$edge) -gt 1 -or $card.x -lt $body.x -or ($body.x+$body.width-$edge) -lt 17 -or $card.width -lt ($body.width-65)){throw "Scroll rows are not aligned to the viewport: $pageName $(ConvertTo-Json $card -Compress)"}
                    }
                    if($pageName -eq 'workbench-action-picker'){
                        $tails=@($bounds.PSObject.Properties | Where-Object {$_.Name -like 'action-picker-tail-*'} | ForEach-Object {$_.Value})
                        if($tails.Count -ne $cards.Count -or @($tails | Where-Object {[math]::Abs(($_.x+$_.width)-($edge-15)) -gt 1 -or [math]::Abs($_.width-112) -gt 1}).Count){throw 'Action picker insert and status column is not aligned'}
                    }
                    if($pageName -eq 'package-bulk-export'){
                        $summary=$bounds.'bulk-export-summary'
                        if($null -eq $summary -or $summary.height -lt 24 -or $summary.height -gt 40){throw "Bulk export summary bar height invalid: $(ConvertTo-Json $summary -Compress)"}
                        $groupHeaders=@($bounds.PSObject.Properties | Where-Object {$_.Name -like 'bulk-export-group-header-*'} | Sort-Object { [int]($_.Name -replace '^bulk-export-group-header-','') })
                        if($groupHeaders.Count -lt 2){throw "Expected at least 2 bulk export groups ($($groupHeaders.Count) measured)"}
                        $prevBottom=$summary.y+$summary.height
                        foreach($entry in $groupHeaders){
                            $idx=$entry.Name -replace '^bulk-export-group-header-',''
                            $gh=$entry.Value
                            $gt=$bounds."bulk-export-group-title-$idx"
                            $gtog=$bounds."bulk-export-group-toggle-$idx"
                            $gcard=$bounds."bulk-export-group-card-$idx"
                            if($null -eq $gt -or $null -eq $gtog -or $null -eq $gcard){throw "Missing bulk export group probes for group $idx"}
                            if($gt.width -lt 120 -or $gt.height -lt 14 -or $gt.height -gt 24){throw "Bulk export group title $idx wrapped or crushed: $(ConvertTo-Json $gt -Compress)"}
                            if($gh.height -lt 24 -or $gh.height -gt 40){throw "Bulk export group header $idx height invalid: $(ConvertTo-Json $gh -Compress)"}
                            if(($gt.x+$gt.width) -gt ($gtog.x+1)){throw "Bulk export group title $idx overlaps toggle"}
                            if($gt.y -lt ($gh.y-1) -or ($gt.y+$gt.height) -gt ($gh.y+$gh.height+1)){throw "Bulk export group title $idx overflows header row"}
                            if(($gh.y+$gh.height) -gt ($gcard.y+1)){throw "Bulk export group header $idx overlaps its card"}
                            if($gh.y -lt ($prevBottom-1)){throw "Bulk export group header $idx overlaps previous section (header.y=$($gh.y), prevBottom=$prevBottom)"}
                            $prevBottom=$gcard.y+$gcard.height
                        }
                    }
                }
            }
            if($pageName -eq 'package-header-collapsed'){
                $settings=$bounds.'open-settings-header';$export=$bounds.'header-bulk-export';$import=$bounds.'header-unified-import';$caption=$bounds.'window-controls'
                Assert-ControlRow $bounds $pageName 28 @('open-settings-header','header-bulk-export','header-unified-import')
                $firstGap=$export.x-$settings.x-$settings.width;$secondGap=$import.x-$export.x-$export.width;$captionGap=$caption.x-$import.x-$import.width
                if([math]::Abs(($caption.y+$caption.height/2)-($import.y+$import.height/2)) -gt 1 -or $firstGap -lt 2 -or $firstGap -gt 8 -or $secondGap -lt 2 -or $secondGap -gt 8 -or $captionGap -lt 6 -or $captionGap -gt 20){throw 'Collapsed title bar actions must remain aligned to each other and the window controls'}
            }
            switch ($pageName) {
                {$_ -in 'library','library-list','library-grouped'} {
                    Assert-ControlRow $bounds $pageName 32 @('library-filter-input','library-tools','library-views') @('library-tools','library-views')
                }
                'search-stage7' {
                    Assert-ControlRow $bounds $pageName 32 @('search-input','search-source-filter','search-unavailable-toggle') @('search-unavailable-toggle')
                    if(!$bounds.'search-song-info'){throw 'Expected a populated search page'}
                }
                {$_ -in $sourcePages} {
                    Assert-ControlRow $bounds $pageName 32 @('source-controls-0','source-move-up','source-move-down')
                    Assert-ControlRow $bounds $pageName 32 @('source-controls-1')
                    Assert-ControlRow $bounds $pageName 20 @('source-enable')
                    $a=$bounds.'source-controls-0';$b=$bounds.'source-controls-1';$toggle=$bounds.'source-enable'
                    if([math]::Abs(($a.y+$a.height/2)-($toggle.y+$toggle.height/2)) -gt 0.75 -or
                       [math]::Abs(($a.x+$a.width)-($b.x+$b.width)) -gt 0.75 -or $a.y+$a.height -gt $b.y) {
                        throw "Source sorting controls and switches are not aligned on $pageName"
                    }
                }
                {$_ -in 'plugin-market','settings-plugins'} {
                    Assert-ControlRow $bounds $pageName 24 @('market-installed','market-browse')
                }
                'settings-plugins' {
                    Assert-ControlRow $bounds $pageName 28 @('packages-import','packages-export','packages-sync')
                }
                'settings-stage7-plugin-group' {
                    Assert-ControlRow $bounds $pageName 32 @('package-rename-input','package-rename-save')
                }
                'plugin-market' {
                    Assert-ControlRow $bounds $pageName 32 @('market-view-tabs','market-refresh','market-options') @('market-view-tabs')
                    Assert-ControlRow $bounds $pageName 32 @('market-search','market-category')
                    Assert-ControlRow $bounds $pageName 32 @('market-install','market-info')
                }
                'settings-stage7-downloads' { Assert-ControlRow $bounds $pageName 32 @('download-template-input','download-save-template') }
                {$_ -in 'settings-stage7-plugin-details','settings-lyrico'} {
                    Assert-ControlRow $bounds $pageName 32 @('plugin-secret-input:apiKey','plugin-secret-toggle:apiKey')
                    Assert-ControlRow $bounds $pageName 32 @('plugin-config-save')
                }
                'settings-lyrico' {
                    Assert-ControlRow $bounds $pageName 32 @('plugin-option:mode')
                    Assert-ControlRow $bounds $pageName 20 @('plugin-option:extra')
                    $switch=$bounds.'plugin-option:extra'; $dropdown=$bounds.'plugin-option:mode'
                    if([math]::Abs(($switch.x+$switch.width)-($dropdown.x+$dropdown.width)) -gt 1){throw 'Plugin options must stay right aligned'}
                }
                'workbench-catalog' { Assert-ControlRow $bounds $pageName 28 @('workbench-action-search','workbench-action-filter') @('workbench-action-filter') }
                'workbench-parameters' { Assert-ControlRow $bounds $pageName 32 @('workbench-action-param-name','workbench-action-param-kind') }
                'workbench-find' { Assert-ControlRow $bounds $pageName 28 @('workbench-find-input','workbench-find-prev') }
                'workbench-run-path' { Assert-ControlRow $bounds $pageName 32 @('workbench-run-path','workbench-run-picker') }
                {$_ -in 'candidates','candidates-filter'} { Assert-ControlRow $bounds $pageName 32 @('match-query-input','match-query-button') }
                'candidates-filter' { Assert-ControlRow $bounds $pageName 32 @('match-source-filter') }
                'command-palette' { Assert-ControlRow $bounds $pageName 32 @('palette-query','palette-close') }
                'settings-about' { Assert-ControlRow $bounds $pageName 32 @('about-update') @('about-update') }
                'settings-ai-models' {
                    Assert-ControlRow $bounds $pageName 54 @('ai-model-name','ai-model-id')
                    Assert-ControlRow $bounds $pageName 32 @('ai-key-input','ai-key-visibility')
                }
                {$_ -in 'lyrics','lyrics-preview','lyrics-timing','lyrics-waveform','lyrics-wrapped','lyrics-calibration'} {
                    Assert-ControlRow $bounds $pageName 28 @('lyric-playback-controls')
                }
                {$_ -in 'lyrics-timing','lyrics-waveform','lyrics-wrapped'} {
                    Assert-ControlRow $bounds $pageName 32 @('lyric-capture-controls')
                }
                'lyrics-structure' { Assert-ControlRow $bounds $pageName 32 @('ttml-toolbar') }
                'lyrics-calibration' { Assert-ControlRow $bounds $pageName 32 @('calibration-actions') }
            }
            $workbenchRoot=$bounds.'workbench-root'
            if($pageName -eq 'workbench-editor' -or ($pageName -eq 'workbench-editor-chat' -and $workbenchRoot.width -ge 1060)){
                $dialog=$bounds.'workbench-editor-modal';$footer=$bounds.'workbench-editor-footer'
                if($null -eq $dialog -or $null -eq $footer){throw 'Workflow editor and footer must remain available beside the chat on wide windows'}
                if($footer.y -lt $dialog.y -or ($footer.y+$footer.height) -gt ($dialog.y+$dialog.height+1)){throw 'Workflow editor footer must stay inside the modal'}
                $properties=$bounds.'flow-properties'
                $names=@('name','threads','version','source','trigger','actions')
                $firstY=$bounds.'flow-field-name'.y
                $secondY=$bounds.'flow-field-source'.y
                $previous=$null
                foreach($name in $names){
                    $field=$bounds."flow-field-$name"
                    $expectedY=if($name -in @('name','threads','version')){$firstY}else{$secondY}
                    if($null -eq $field -or $field.height -ne 32 -or $field.y -ne $expectedY){throw "Workflow field $name must align at 32px"}
                    if($field.x -lt $properties.x -or ($field.x+$field.width) -gt ($properties.x+$properties.width)){throw "Workflow field $name outside toolbar"}
                    if($previous -and $field.y -eq $previous.y -and $field.x -lt ($previous.x+$previous.width)){throw "Workflow field $name overlaps the previous field"}
                    if($name -ne 'actions'){
                        $label=$bounds."flow-label-$name"
                        if($null -eq $label -or $label.height -ne 18 -or $label.y+22 -ne $field.y){throw "Workflow label $name misaligned"}
                    }
                    $previous=$field
                }
                if($dialog.width -ge 860 -and $firstY -ne $secondY){throw 'Wide workflow toolbar should occupy a single row'}
                if($firstY -ne $secondY -and $secondY -lt ($firstY+54)){throw 'Workflow toolbar rows overlap'}
                foreach($tool in @('mode','wire','layout','inspector')){
                    $button=$bounds."flow-field-$tool"
                    # Absolute probes inside a bordered button measure its padding box.
                    if($null -eq $button -or $button.height -notin @(30,32) -or ($button.y+$button.height/2) -ne ($secondY+16)){throw "Workflow action $tool is off center"}
                }
                $stepList=$bounds.'workbench-editor-step-list';$parameterPanel=$bounds.'workbench-editor-parameter-panel'
                if($null -eq $stepList -or $stepList.height -lt 100){throw 'Workflow editor must keep a bounded, usable step list'}
                if($null -eq $parameterPanel -or $parameterPanel.height -lt 100 -or $parameterPanel.x -lt $dialog.x -or ($parameterPanel.x+$parameterPanel.width) -gt ($dialog.x+$dialog.width+1) -or ($parameterPanel.y+$parameterPanel.height) -gt ($footer.y+1)){throw 'Selected action parameters must remain usable inside the workflow editor'}
            }
            if($pageName -eq 'workbench-editor-chat'){
                $chat=$bounds.'workbench-chat-pane';$history=$bounds.'workbench-chat-history';$chatFooter=$bounds.'workbench-chat-footer';$editor=$bounds.'workbench-editor-modal'
                if($history.height -lt 100 -or ($history.y+$history.height) -gt ($chatFooter.y+1) -or ($chatFooter.y+$chatFooter.height) -gt ($chat.y+$chat.height+1)){throw 'Chat must keep a usable history viewport and an accessible footer'}
                if($workbenchRoot.width -lt 1060){
                    if($null -ne $editor -or [math]::Abs($chat.width-$workbenchRoot.width) -gt 1){throw 'Narrow chat must take the complete editing area'}
                }elseif($null -eq $editor -or ($editor.x+$editor.width) -gt ($chat.x+1) -or $chat.width -lt 300){throw 'Wide chat must sit beside the workflow editor'}
            }
            if($pageName -in 'workbench-run','workbench-run-path'){
                $dialog=$bounds.'workbench-run-dialog';$scroll=$bounds.'workbench-run-scroll';$footer=$bounds.'workbench-run-footer'
                if($scroll.height -lt 100 -or ($scroll.y+$scroll.height) -gt ($footer.y+1) -or ($footer.y+$footer.height) -gt ($dialog.y+$dialog.height+1)){throw 'Run wizard content and footer must stay inside the dialog'}
            }
            if($pageName -eq 'workbench'){
                $folder=$bounds.'workbench-folder-row'
                if($null -eq $folder -or [math]::Abs($folder.height-40) -gt 2){throw 'Expected the 40px folder heading at rest'}
                if($bounds.'workbench-sticky-group'){throw 'An unscrolled folder must only render its natural header'}
            }
            if($pageName -eq 'workbench-mixed'){
                & (Join-Path $PSScriptRoot 'check-workbench-groups.ps1') -Process $appProcess -Bounds $bounds -LayoutPath $boundsPath
            }
            if($pageName -eq 'workbench-scroll'){
                $panel=$bounds.'workbench-flow-panel';$list=$bounds.'workbench-flow-list'
                if($null -eq $list -or $list.height -lt 100 -or $list.height -gt ($panel.height-30)){throw 'Workflow list must have its own bounded scroll viewport'}
                $flowItem=$bounds.'workbench-flow-item'
                if($null -eq $flowItem -or [math]::Abs($flowItem.height-44) -gt 2){throw 'Workflow rows must use their 44px height'}
                if([math]::Abs($flowItem.x-$list.x) -gt 1 -or [math]::Abs($flowItem.width-$list.width) -gt 1 -or $flowItem.y -ge ($list.y+$list.height) -or ($flowItem.y+$flowItem.height) -le $list.y){throw 'Measured workflow row must intersect and fill its virtualized viewport'}
                $files=$bounds.'workbench-assets-viewport';$sticky=$bounds.'workbench-sticky-group'
                $asset=$bounds.'workbench-grouped-asset';$assetContent=$bounds.'workbench-grouped-asset-content'
                if($null -eq $sticky -or [math]::Abs($sticky.height-40) -gt 2 -or [math]::Abs($sticky.y-$files.y) -gt 1 -or ($sticky.y+$sticky.height) -gt ($files.y+$files.height+1)){throw 'Workbench folder heading must stay pinned at the compact row height'}
                if($null -eq $asset -or [math]::Abs($asset.height-40) -gt 2){throw 'Workbench files must use their 40px height'}
                if($null -eq $assetContent -or $assetContent.x -lt ($sticky.x+20)){throw 'Workbench file content must be indented beneath its folder heading'}
            }
            if($pageName -eq 'workbench-actions'){
                $dialog=$bounds.'workbench-action-library';$editor=$bounds.'workbench-action-editor'
                if($null -eq $dialog -or $null -eq $editor){throw 'Action designer probes are missing'}
                if([math]::Abs($dialog.width-$workbenchRoot.width) -gt 1 -or [math]::Abs($dialog.height-$workbenchRoot.height) -gt 1){throw 'Action library must fill the workbench content area'}
                $scroll=$bounds.'workbench-action-scroll';$footer=$bounds.'workbench-action-footer'
                if($null -eq $scroll -or $scroll.height -lt 120 -or $scroll.y -lt $editor.y -or ($scroll.y+$scroll.height) -gt ($footer.y+1)){throw 'Action editor must have a visible, independently scrollable content area'}
                if($null -eq $footer -or $footer.height -lt 34 -or ($footer.y+$footer.height) -gt ($dialog.y+$dialog.height+1)){throw 'Action save button must stay in the fixed footer'}
            }
            if($pageName -like 'library*'){
                $item=if($pageName -eq 'library-grouped'){$bounds.'library-grouped-track'}else{$bounds.'library-item'}
                $viewport=$bounds.'library-list'
                if($pageName -ne 'library-grouped' -and $null -ne $item -and ($item.y+$item.height) -gt ($viewport.y+$viewport.height+1)){throw "First music card clipped by footer: $pageName"}
                if($pageName -eq 'library-grouped'){
                    $sticky=$bounds.'library-sticky-folder-group'
                    $groupedItem=$bounds.'library-grouped-track'
                    if($null -eq $sticky -or $sticky.height -lt 77){throw 'Sticky folder heading must match the taller grouped row height'}
                    if([math]::Abs($sticky.y-$viewport.y) -gt 1 -or ($sticky.y+$sticky.height) -gt ($viewport.y+$viewport.height+1)){throw 'Sticky folder heading must stay inside the library viewport'}
                    if($null -eq $groupedItem -or $groupedItem.x -lt ($viewport.x+40)){throw 'Grouped music cards must be indented from folder headings'}
                }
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
                if($pageName -eq 'lyrics-structure'){
                    $row=$bounds.'ttml-tree-row'
                    $content=$bounds.'ttml-tree-row-content'
                    if($null -eq $row -or $null -eq $content -or $row.height -le 0 -or [math]::Abs($row.height-$content.height) -gt 1){throw 'TTML tree text column must fill its row height'}
                    if([math]::Abs(($row.y+$row.height/2)-($content.y+$content.height/2)) -gt 1){throw 'TTML tree text column must be vertically centered in its row'}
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
            if($pageName -in @('settings-appearance','settings-glass','settings-themes')){
                $requested=$Size.Split('x')
                if([Math]::Abs($bounds.window.width-[int]$requested[0]) -gt 0.75 -or [Math]::Abs($bounds.window.height-[int]$requested[1]) -gt 0.75){
                    throw "Unexpected restored client size on $pageName (requested $Size): $($bounds.window | ConvertTo-Json -Compress)"
                }
            }
            if($pageName -eq 'settings-themes'){
                # The gallery is vertically scrollable. Test all cards, including those below the fold.
                $cards=@(0..11 | ForEach-Object { $bounds."theme-card-$_" })
                $sidebar=$bounds.'sidebar-resize'
                $left=if($sidebar){$sidebar.x+$sidebar.width/2}else{0}
                $available=$bounds.window.width-$left
                $columns=@($cards | Where-Object { [Math]::Abs($_.y-$cards[0].y) -le 1 }).Count
                if(($available -le 540 -and $columns -ne 1) -or ($available -ge 880 -and $columns -ne 3)){
                    throw "Unexpected gallery column count $columns for width $available"
                }
                for($i=0;$i -lt 12;$i++){
                    $card=$cards[$i]
                    if(!$card -or $card.width -lt 255 -or $card.height -lt 80 -or $card.x -lt $left -or $card.x+$card.width -gt $bounds.window.width+1){
                        throw "Invalid gallery card $i at $Size"
                    }
                    for($j=0;$j -lt $i;$j++){
                        $other=$cards[$j]
                        if($card.x -lt $other.x+$other.width -and $other.x -lt $card.x+$card.width -and $card.y -lt $other.y+$other.height -and $other.y -lt $card.y+$card.height){
                            throw "Gallery cards $i and $j overlap"
                        }
                    }
                }
            }elseif($pageName -like 'settings*'){
                $controlProps=@($bounds.PSObject.Properties | Where-Object {$_.Name -like 'settings-control:*'})
                # Rows built with ui::row emit these probes; pages of cards (plugins) do not.
                $rowPages=@('settings','settings-general','settings-appearance','settings-glass','settings-audio-outputs','settings-sources','settings-lyric-sources')
                if($controlProps.Count -eq 0 -and $pageName -in $rowPages){throw "Settings rows are missing layout probes: $pageName"}
                $edges=@($controlProps | ForEach-Object {[math]::Round($_.Value.x+$_.Value.width,1)} | Select-Object -Unique)
                if($edges.Count -gt 1 -and (($edges | Measure-Object -Maximum).Maximum-($edges | Measure-Object -Minimum).Minimum) -gt 1){throw "Settings controls not aligned: $edges"}
                if($edges.Count -eq 0 -and $pageName -notin 'settings-plugins','settings-ai-models' -and $pageName -notin $sourcePages){Write-Warning "No ui::row controls on $pageName; alignment skipped"}
                $window=$bounds.window
                $helpIcons=@($bounds.PSObject.Properties | Where-Object {$_.Name -like 'settings-info:*'})
                if($pageName -in @('settings-general','settings-appearance','settings-glass') -and !$helpIcons.Count){
                    throw "Missing inline help icons: $pageName"
                }
                foreach($property in $helpIcons){
                    $name=$property.Name.Substring('settings-info:'.Length)
                    $title=$bounds."settings-title:$name"
                    $info=$property.Value
                    $gap=$info.x-($title.x+$title.width)
                    $dy=[Math]::Abs(($title.y+$title.height/2)-($info.y+$info.height/2))
                    if(!$title -or $info.width -le 0 -or $info.height -le 0 -or $gap -lt 0 -or $gap -gt 9 -or $dy -gt 1){
                        throw "Help icon is not aligned with its title on $pageName/$name (gap $gap, center offset $dy)"
                    }
                }
                foreach($property in $bounds.PSObject.Properties | Where-Object {$_.Name -like 'settings-control:*'}) {
                    $control=$property.Value
                    if($control.x -lt 0 -or ($control.x+$control.width) -gt $window.width){throw "Settings control outside viewport: $pageName/$($property.Name)"}
                }
            }
            if((Test-Path -LiteralPath $crashLog -PathType Leaf) -and (Get-Item -LiteralPath $crashLog).Length -gt $previousCrashSize){
                throw "MusicDesk panicked on $pageName ($Size). See $crashLog"
            }
            $appProcess.Refresh()
            $responding=-not $appProcess.HasExited -and $appProcess.Responding
            if(-not $responding){
                throw "MusicDesk exited or stopped responding on $pageName ($Size)"
            }
            $record=[pscustomobject]@{page=$pageName;size=$Size;responding=$responding;bounds=$bounds;interaction=$interaction;passed=$true}
            $results+=$record
            Write-Output ([pscustomobject]@{page=$pageName;size=$Size;responding=$record.responding;interaction=$interaction;passed=$true}|ConvertTo-Json -Depth 8 -Compress)
        } finally {
            if(-not $appProcess.HasExited){Stop-Process -Id $appProcess.Id -Force;$null=$appProcess.WaitForExit(10000)}
        }
    }
    $pageSet = $Pages -join '-'
    if ($pageSet.Length -gt 80) {
        $sha = [Security.Cryptography.SHA256]::Create()
        try {
            $hashBytes = $sha.ComputeHash([Text.Encoding]::UTF8.GetBytes($pageSet))
        }
        finally {
            $sha.Dispose()
        }
        $pageSet = 'batch-' + [BitConverter]::ToString($hashBytes).Replace('-', '').Substring(0, 12).ToLowerInvariant()
    }
    $reportName = "results-$Size-sidebar$SidebarWidth-$pageSet.json"
    $results | ConvertTo-Json -Depth 8 | Set-Content -LiteralPath (Join-Path $acceptanceRoot $reportName) -Encoding utf8
} finally {
    foreach($name in $previousEnvironment.Keys){[Environment]::SetEnvironmentVariable($name,$previousEnvironment[$name],'Process')}
}
