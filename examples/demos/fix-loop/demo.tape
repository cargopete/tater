# Renders demo.gif. Use `examples/demos/record.sh fix-loop`, which also shrinks the result.
Output examples/demos/fix-loop/demo.gif
Set Shell "bash"
Set FontFamily "JetBrainsMono Nerd Font Mono"
Set FontSize 18
Set Width 1240
Set Height 860
Set Padding 22
Set Framerate 20
Set TypingSpeed 35ms
Set WaitTimeout 120s
Set Theme { "name": "tato", "background": "#171513", "foreground": "#e6dfd2", "cursor": "#e9b23c", "selection": "#3a352f", "black": "#171513", "red": "#e2583e", "green": "#92b85c", "yellow": "#e9b23c", "blue": "#6ca6be", "magenta": "#b58a9a", "cyan": "#7fb3a8", "white": "#e6dfd2", "brightBlack": "#847e74", "brightRed": "#e2583e", "brightGreen": "#92b85c", "brightYellow": "#e9b23c", "brightBlue": "#6ca6be", "brightMagenta": "#b58a9a", "brightCyan": "#7fb3a8", "brightWhite": "#ffffff" }

Hide
Type "unset NO_COLOR; export PS1='$ ' && cargo build --release --quiet --bins --examples && clear" Enter
Wait+Line@120s /^\$\s*$/
Show
Type "examples/demos/fix-loop/run.sh --speed 5" Sleep 300ms Enter
Wait+Line /^\$\s*$/
Sleep 6s
