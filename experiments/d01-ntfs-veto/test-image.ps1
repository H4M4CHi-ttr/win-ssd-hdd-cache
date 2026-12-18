$ErrorActionPreference='Stop'
$impl=Join-Path $PSScriptRoot 'TrialImageRead.cs'
$null=Add-Type -Path $impl -ReferencedAssemblies 'System.dll','System.Core.dll','System.Xml.dll'
$name='D01Veto.sys'
$path=[IO.Path]::GetTempFileName()
$sys='\Device\Mock\D01Veto.sys'
function Invoke-Sample([string]$case,[string]$xml,[bool]$ok){
 [IO.File]::WriteAllText($path,$xml,[Text.UTF8Encoding]::new($false))
 $matched=$false
 try {
  $r=[TrialImageRead]::Inspect($path,$name)
  $matched=$r.Image -ieq $sys -and $r.Loss.EventsLost -eq 0 -and ($r.Loss.BuffersLost -eq 0 -or $r.Loss.LogBuffersLost -eq 0)
 } catch {if($ok){throw}}
 if($matched -ne $ok){throw ('unexpected classification '+$case)}
 "$case ok"
}
try{
 $evt='<Event xmlns="http://schemas.microsoft.com/win/2004/08/events/event"><System><Provider Guid="{9e814aad-3204-11d2-9a82-006008a86939}"/><Opcode>10</Opcode></System><EventData><Data Name="FileName">\Device\Mock\D01Veto.sys</Data></EventData></Event>'
 $loss='<Event xmlns="http://schemas.microsoft.com/win/2004/08/events/event"><System><Provider Guid="{9e814aad-3204-11d2-9a82-006008a86939}"/><Opcode>0</Opcode></System><EventData><Data Name="EventsLost">0</Data><Data Name="BuffersLost">0</Data></EventData></Event>'
 $good='<Events>'+$loss+$evt+'</Events>'
 Invoke-Sample 'valid' $good $true
 Invoke-Sample 'log buffers' ($good.Replace('BuffersLost','LogBuffersLost')) $true
 Invoke-Sample 'absent image' ($good.Replace($evt,'')) $false
 Invoke-Sample 'duplicate' ($good.Replace($evt,$evt+$evt)) $false
 Invoke-Sample 'different directory' ($good.Replace('Mock','Else')) $false
 Invoke-Sample 'suffix' ($good.Replace('D01Veto.sys','OtherD01Veto.sys')) $false
 Invoke-Sample 'rundown' ($good.Replace('>10<','>3<')) $false
 Invoke-Sample 'not filename' ($good.Replace('FileName','Other')) $false
 Invoke-Sample 'duplicate opcode' ($good.Replace('<Opcode>10</Opcode>','<Opcode>10</Opcode><Opcode>10</Opcode>')) $false
 Invoke-Sample 'missing counters' ($good.Replace($loss,'')) $false
 Invoke-Sample 'missing buffer' ($good.Replace('BuffersLost','Unknown')) $false
 Invoke-Sample 'non numeric' ($good.Replace('EventsLost">0','EventsLost">x')) $false
 Invoke-Sample 'positive loss' ($good.Replace('BuffersLost">0','BuffersLost">1')) $false
 Invoke-Sample 'late loss' ($good.Replace('</Events>',$loss.Replace('EventsLost">0','EventsLost">2')+'</Events>')) $false
 Invoke-Sample 'negative loss' ($good.Replace('EventsLost">0','EventsLost">-1')) $false
 Invoke-Sample 'wrong provider' ($good.Replace('9e814aad','00000000')) $false
 Invoke-Sample 'nested event' ($good.Replace('</EventData>','<Event/></EventData>')) $false
 Invoke-Sample 'one good and one unrelated path' ($good.Replace($evt,$evt+$evt.Replace('\Mock\','\Other\'))) $false
 Invoke-Sample 'real time loss' ($good.Replace('</Events>',$loss.Replace('EventsLost">0','RealTimeBuffersLost">1')+'</Events>')) $false
 Invoke-Sample 'counter overflow' ($good.Replace('EventsLost">0','EventsLost">18446744073709551616')) $false
 Invoke-Sample 'truncated' ($good.Substring(0,$good.Length-1)) $false
 Invoke-Sample 'dtd' ('<!DOCTYPE Events [<!ENTITY i "0">]>'+$good) $false
 $good=$good.Replace($name,'p04-iscsi-lab.sys')
 $name='p04-iscsi-lab.sys'
 $sys='\Device\Mock\p04-iscsi-lab.sys'
 Invoke-Sample 'other approved image' $good $true
 $name='D01Witness.sys'
 $sys='\Device\Mock\D01Witness.sys'
 $witness=$evt.Replace('D01Veto.sys',$name)
 $both=$good.Replace('</Events>',$evt+$witness+'</Events>')
 Invoke-Sample 'paired lower observer' $both $true
 Invoke-Sample 'no lower load' $good $false
 Invoke-Sample 'duplicate lower load' ($both.Replace($witness,$witness+$witness)) $false
 Invoke-Sample 'wrong lower path' ($both.Replace($sys,'\Device\Other\D01Witness.sys')) $false
 $name='D01Veto.sys'
 $sys='\Device\Mock\D01Veto.sys'
 Invoke-Sample 'paired upper veto' $both $true
 $large=[IO.File]::Open($path,'Open','Write','None')
 try{$large.SetLength(24MB+1)}finally{$large.Dispose()}
 $closed=$false
 try{$null=[TrialImageRead]::Inspect($path,$name)}catch{$closed=$_.Exception.GetBaseException() -is [IO.InvalidDataException]}
 if(-not $closed){throw 'report size limit not enforced'}
 'oversize ok'
}finally{if(Test-Path -LiteralPath $path){Remove-Item -LiteralPath $path -Force}}
