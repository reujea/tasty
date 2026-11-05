<!-- source-hash: c9d1759bc3d8 -->
# Agent session tab

An agent session tab opens a Claude Code or pi session as a chat view instead of a terminal. Right-click an empty spot on the tab strip and choose **New Agent Session** to open the start screen.

## Slash menu

Type `/` in the input box to get a list to pick from. Use ↑ and ↓ to move, Tab to fill in the choice, and Enter to send a finished command or fill in an unfinished one. Esc closes only the list.

- The top holds the eight commands the tab handles directly: `/add-dir`, `/clear`, `/compact`, `/context`, `/cost`, `/model`, `/reload-plugins` and `/reload-skills`.
- Below them come the **skills** available in this session, with their descriptions: your user skills, skills from plugins you have enabled (`plugin:skill`), and project skills in the working folder, its parent folders and any added folders.
- The list is built when the tab connects to the session, so it shows before you send the first message. After adding or changing a skill, send `/reload-skills` and the list updates without clearing what you are typing.
- Claude Code's built-in commands (such as `/init`) and built-in skills are not listed. You can still type them in the input box and send them.
- A pi session lists only `/add-dir`, `/clear` and `/compact`.
