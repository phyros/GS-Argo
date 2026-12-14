!macro NSIS_HOOK_POSTINSTALL
  nsExec::ExecToLog 'netsh advfirewall firewall add rule name="Argo Discovery (UDP 53317)" dir=in action=allow protocol=UDP localport=53317 profile=private'
  nsExec::ExecToLog 'netsh advfirewall firewall add rule name="Argo Transfer (TCP 53318)" dir=in action=allow protocol=TCP localport=53318 profile=private'
!macroend

!macro NSIS_HOOK_POSTUNINSTALL
  nsExec::ExecToLog 'netsh advfirewall firewall delete rule name="Argo Discovery (UDP 53317)"'
  nsExec::ExecToLog 'netsh advfirewall firewall delete rule name="Argo Transfer (TCP 53318)"'
!macroend
