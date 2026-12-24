' Starts llama-swap hidden at Windows sign-in (copied into the Startup folder).
' Listens on 127.0.0.1:8081 only; models load on demand and unload after 300 s idle.
Set sh = CreateObject("WScript.Shell")
sh.CurrentDirectory = "D:\models"
sh.Run "cmd /c ""D:\models\bin\llama-swap\llama-swap.exe --config D:\models\llama-swap.yaml --listen 127.0.0.1:8081 >> D:\models\llama-swap.out 2>> D:\models\llama-swap.err""", 0, False
