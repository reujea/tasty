<!-- source-hash: d31e9c52ad0a -->
# Agent session tab

An agent session tab opens a Claude Code or pi session as a chat view instead of a terminal. Right-click an empty spot on the tab strip and choose **New Agent Session** to open the start screen.

## Slash menu

Type `/` in the input box to get a list to pick from. Use ↑ and ↓ to move, Tab to fill in the choice, and Enter to send a finished command or fill in an unfinished one. Esc closes only the list.

- The top holds the eight commands the tab handles directly: `/add-dir`, `/clear`, `/compact`, `/context`, `/cost`, `/model`, `/reload-plugins` and `/reload-skills`.
- Below them come the **skills** available in this session, with their descriptions: your user skills, skills from plugins you have enabled (`plugin:skill`), and project skills in the working folder, its parent folders and any added folders.
- The list is built when the tab connects to the session, so it shows before you send the first message. After adding or changing a skill, send `/reload-skills` and the list updates without clearing what you are typing.
- Claude Code's built-in commands (such as `/init`) and built-in skills are not listed. You can still type them in the input box and send them.
- A pi session lists only `/add-dir`, `/clear` and `/compact`.

## Agent log

Click the **Agent log** line at the top of the conversation to open a panel on the right of the tab. It shows what the agent has done since the last `/clear` or `/compact`. The panel is read-only: click the line again or ✕ to close it, and ↻ to read it again right away.

- The **Current agent** card at the top lists the tools this conversation's agent called, in order. Each line shows the time, success (✔) or failure (✖), the tool name and a short summary of its input (the command it ran, the file it opened, the pattern it searched for and so on).
- Below it come **subagent** cards (the task given, the answer returned and the steps) and **background task** cards (kind, description and running, done, failed or stopped), running ones first and newest first. Finished tasks stay until the next `/clear` or `/compact`.
- Click a card to expand its steps. When the log updates, expanded cards and the scroll position stay as they are.
- The panel opens by itself when a new subagent starts. If you close it, it stays closed until the next new subagent.
- Each card shows its latest 200 steps; older ones are folded into an "N earlier steps omitted" line.
- Work handed to another tab shows in that tab's log. The log is not available for pi sessions.

## Settings

The **Agent Session** page in Settings controls how chat tabs behave. Each feature has a note under its switch that says when and why it runs.

- **Conversation history**: how many turns a tab keeps in memory (0 keeps all) and whether overflow turns move to disk.
- **Automatic context cost control**: when the context reaches a threshold, the tab runs project sync to record the current state and the resume point in documents, then compacts. Claude Code's automatic compact writes no documents, so this runs first. Each of the three features below can be turned off, and its threshold field stays visible when it is off.
  - **Sync while working**: when the context at the end of a turn passes the threshold (400,000 tokens by default), the tab syncs after it has been quiet for 60 seconds. If the context is 200,000 tokens or more over the threshold, it syncs right away. The threshold is lowered so it never exceeds 90% of the context window.
  - **Sync when idle**: one minute before a resting tab's prompt cache goes cold (240 s/3,540 s), the tab syncs if the context is at or above the threshold (150,000 tokens by default). This avoids the cost of writing a large context to a cold cache again.
  - **Sync before 5-hour/7-day usage limits**: when the larger of the 5-hour and 7-day usage limits reaches the percentage you set (90% by default), the tab syncs once before the limit cuts the session off. This happens once until the limit resets. Usage is only reported for agents logged in with claude.ai, so it does not run for API key agents.
  - The sync instruction and the compact focus instruction are shown read-only.
- **Session management**:
  - **Release idle sessions**: shuts down the claude process of a tab that has rested long enough, to save memory. A session with background work left is not released, and the next message starts it again and continues the conversation.
  - **Prompt cache rewrite notices**: the status line and a notice line tell you when the whole conversation is written to the cache again although the session did not rest.
  - **Memory saver**: hidden chat tabs drop their page to save memory. The conversation and unsent drafts stay. Off by default.
- **API traffic shaping**: when on, the agents' API traffic is kept under the upload and download rates you set.
