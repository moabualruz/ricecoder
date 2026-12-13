//! Command blocks widget for grouped command display

use std::time::{SystemTime, UNIX_EPOCH};

/// Command execution status
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CommandStatus {
    /// Command is pending execution
    Pending,
    /// Command is currently executing
    Running,
    /// Command completed successfully
    Success,
    /// Command failed with error
    Failed,
    /// Command was cancelled
    Cancelled,
}

impl CommandStatus {
    /// Get display text for the status
    pub fn display_text(&self) -> &'static str {
        match self {
            CommandStatus::Pending => "⏳ Pending",
            CommandStatus::Running => "⚙️  Running",
            CommandStatus::Success => "✓ Success",
            CommandStatus::Failed => "✗ Failed",
            CommandStatus::Cancelled => "⊘ Cancelled",
        }
    }

    /// Get short display text
    pub fn short_text(&self) -> &'static str {
        match self {
            CommandStatus::Pending => "pending",
            CommandStatus::Running => "running",
            CommandStatus::Success => "success",
            CommandStatus::Failed => "failed",
            CommandStatus::Cancelled => "cancelled",
        }
    }
}

/// A single command in a block
#[derive(Debug, Clone)]
pub struct Command {
    /// Command text
    pub text: String,
    /// Command status
    pub status: CommandStatus,
    /// Command output
    pub output: String,
    /// Exit code (if completed)
    pub exit_code: Option<i32>,
    /// Timestamp when command was created
    pub created_at: u64,
    /// Timestamp when command started
    pub started_at: Option<u64>,
    /// Timestamp when command finished
    pub finished_at: Option<u64>,
}

impl Command {
    /// Create a new command
    pub fn new(text: impl Into<String>) -> Self {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();

        Self {
            text: text.into(),
            status: CommandStatus::Pending,
            output: String::new(),
            exit_code: None,
            created_at: now,
            started_at: None,
            finished_at: None,
        }
    }

    /// Start executing the command
    pub fn start(&mut self) {
        self.status = CommandStatus::Running;
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        self.started_at = Some(now);
    }

    /// Append output to the command
    pub fn append_output(&mut self, output: &str) {
        self.output.push_str(output);
    }

    /// Mark command as completed
    pub fn complete(&mut self, exit_code: i32) {
        self.status = if exit_code == 0 {
            CommandStatus::Success
        } else {
            CommandStatus::Failed
        };
        self.exit_code = Some(exit_code);
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        self.finished_at = Some(now);
    }

    /// Mark command as cancelled
    pub fn cancel(&mut self) {
        self.status = CommandStatus::Cancelled;
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        self.finished_at = Some(now);
    }

    /// Get the duration of command execution in seconds
    pub fn duration_secs(&self) -> Option<u64> {
        match (self.started_at, self.finished_at) {
            (Some(start), Some(end)) => Some(end - start),
            (Some(start), None) => {
                let now = SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_secs();
                Some(now - start)
            }
            _ => None,
        }
    }

    /// Check if command is complete
    pub fn is_complete(&self) -> bool {
        matches!(
            self.status,
            CommandStatus::Success | CommandStatus::Failed | CommandStatus::Cancelled
        )
    }
}

/// A block of related commands
#[derive(Debug, Clone)]
pub struct CommandBlock {
    /// Block ID
    pub id: String,
    /// Block title/description
    pub title: String,
    /// Commands in the block
    pub commands: Vec<Command>,
    /// Whether block is collapsed
    pub collapsed: bool,
    /// Selected command index
    pub selected_command: Option<usize>,
    /// Block creation timestamp
    pub created_at: u64,
}

impl CommandBlock {
    /// Create a new command block
    pub fn new(id: impl Into<String>, title: impl Into<String>) -> Self {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();

        Self {
            id: id.into(),
            title: title.into(),
            commands: Vec::new(),
            collapsed: false,
            selected_command: None,
            created_at: now,
        }
    }

    /// Add a command to the block
    pub fn add_command(&mut self, command: Command) {
        self.commands.push(command);
    }

    /// Get the overall status of the block
    pub fn overall_status(&self) -> CommandStatus {
        if self.commands.is_empty() {
            return CommandStatus::Pending;
        }

        // If any command is running, block is running
        if self
            .commands
            .iter()
            .any(|c| c.status == CommandStatus::Running)
        {
            return CommandStatus::Running;
        }

        // If any command failed, block failed
        if self
            .commands
            .iter()
            .any(|c| c.status == CommandStatus::Failed)
        {
            return CommandStatus::Failed;
        }

        // If any command is pending, block is pending
        if self
            .commands
            .iter()
            .any(|c| c.status == CommandStatus::Pending)
        {
            return CommandStatus::Pending;
        }

        // If any command is cancelled, block is cancelled
        if self
            .commands
            .iter()
            .any(|c| c.status == CommandStatus::Cancelled)
        {
            return CommandStatus::Cancelled;
        }

        // All commands succeeded
        CommandStatus::Success
    }

    /// Toggle collapsed state
    pub fn toggle_collapsed(&mut self) {
        self.collapsed = !self.collapsed;
    }

    /// Get visible commands
    pub fn visible_commands(&self) -> Vec<&Command> {
        if self.collapsed {
            Vec::new()
        } else {
            self.commands.iter().collect()
        }
    }

    /// Select next command
    pub fn select_next_command(&mut self) {
        match self.selected_command {
            None => {
                if !self.commands.is_empty() {
                    self.selected_command = Some(0);
                }
            }
            Some(idx) if idx < self.commands.len() - 1 => {
                self.selected_command = Some(idx + 1);
            }
            _ => {}
        }
    }

    /// Select previous command
    pub fn select_prev_command(&mut self) {
        match self.selected_command {
            Some(idx) if idx > 0 => {
                self.selected_command = Some(idx - 1);
            }
            Some(0) => {
                self.selected_command = None;
            }
            _ => {}
        }
    }

    /// Get the selected command
    pub fn get_selected_command(&self) -> Option<&Command> {
        self.selected_command.and_then(|idx| self.commands.get(idx))
    }

    /// Get the selected command (mutable)
    pub fn get_selected_command_mut(&mut self) -> Option<&mut Command> {
        let idx = self.selected_command?;
        self.commands.get_mut(idx)
    }

    /// Get total duration of all commands
    pub fn total_duration_secs(&self) -> u64 {
        self.commands.iter().filter_map(|c| c.duration_secs()).sum()
    }

    /// Get the number of successful commands
    pub fn success_count(&self) -> usize {
        self.commands
            .iter()
            .filter(|c| c.status == CommandStatus::Success)
            .count()
    }

    /// Get the number of failed commands
    pub fn failed_count(&self) -> usize {
        self.commands
            .iter()
            .filter(|c| c.status == CommandStatus::Failed)
            .count()
    }

    /// Get the number of running commands
    pub fn running_count(&self) -> usize {
        self.commands
            .iter()
            .filter(|c| c.status == CommandStatus::Running)
            .count()
    }
}

/// Copy action type
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CopyActionType {
    /// Copy entire block (command + output + status)
    Block,
    /// Copy command text only
    Command,
    /// Copy output only
    Output,
}

/// Command blocks widget
pub struct CommandBlocksWidget {
    /// Blocks in the widget
    pub blocks: Vec<CommandBlock>,
    /// Selected block index
    pub selected_block: Option<usize>,
    /// Scroll offset
    pub scroll: usize,
    /// Last copy action result
    pub last_copy_result: Option<Result<CopyActionType, String>>,
}

impl CommandBlocksWidget {
    /// Create a new command blocks widget
    pub fn new() -> Self {
        Self {
            blocks: Vec::new(),
            selected_block: None,
            scroll: 0,
            last_copy_result: None,
        }
    }

    /// Add a block
    pub fn add_block(&mut self, block: CommandBlock) {
        self.blocks.push(block);
    }

    /// Select next block
    pub fn select_next_block(&mut self) {
        match self.selected_block {
            None => {
                if !self.blocks.is_empty() {
                    self.selected_block = Some(0);
                }
            }
            Some(idx) if idx < self.blocks.len() - 1 => {
                self.selected_block = Some(idx + 1);
            }
            _ => {}
        }
    }

    /// Select previous block
    pub fn select_prev_block(&mut self) {
        match self.selected_block {
            Some(idx) if idx > 0 => {
                self.selected_block = Some(idx - 1);
            }
            Some(0) => {
                self.selected_block = None;
            }
            _ => {}
        }
    }

    /// Get the selected block
    pub fn get_selected_block(&self) -> Option<&CommandBlock> {
        self.selected_block.and_then(|idx| self.blocks.get(idx))
    }

    /// Get the selected block (mutable)
    pub fn get_selected_block_mut(&mut self) -> Option<&mut CommandBlock> {
        let idx = self.selected_block?;
        self.blocks.get_mut(idx)
    }

    /// Toggle selected block collapsed state
    pub fn toggle_selected_block_collapsed(&mut self) {
        if let Some(block) = self.get_selected_block_mut() {
            block.toggle_collapsed();
        }
    }

    /// Clear all blocks
    pub fn clear(&mut self) {
        self.blocks.clear();
        self.selected_block = None;
        self.scroll = 0;
    }

    /// Get total number of commands across all blocks
    pub fn total_commands(&self) -> usize {
        self.blocks.iter().map(|b| b.commands.len()).sum()
    }

    /// Get total number of successful commands
    pub fn total_success(&self) -> usize {
        self.blocks.iter().map(|b| b.success_count()).sum()
    }

    /// Get total number of failed commands
    pub fn total_failed(&self) -> usize {
        self.blocks.iter().map(|b| b.failed_count()).sum()
    }

    /// Get total number of running commands
    pub fn total_running(&self) -> usize {
        self.blocks.iter().map(|b| b.running_count()).sum()
    }

    /// Copy selected block content
    pub fn copy_selected_block(&mut self, action_type: CopyActionType) -> Result<(), String> {
        let block = self
            .get_selected_block()
            .ok_or_else(|| "No block selected".to_string())?;

        let cmd = block
            .get_selected_command()
            .ok_or_else(|| "No command selected in block".to_string())?;

        match action_type {
            CopyActionType::Block => {
                let content = format!(
                    "Command: {}\nStatus: {}\nOutput:\n{}",
                    cmd.text,
                    cmd.status.display_text(),
                    cmd.output
                );
                self.copy_to_clipboard(&content)?;
            }
            CopyActionType::Command => {
                self.copy_to_clipboard(&cmd.text)?;
            }
            CopyActionType::Output => {
                self.copy_to_clipboard(&cmd.output)?;
            }
        }

        self.last_copy_result = Some(Ok(action_type));
        Ok(())
    }

    /// Copy all blocks content
    pub fn copy_all_blocks(&mut self) -> Result<(), String> {
        let mut content = String::new();

        for (block_idx, block) in self.blocks.iter().enumerate() {
            if block_idx > 0 {
                content.push_str("\n\n");
            }

            content.push_str(&format!("=== Block: {} ===\n", block.title));

            for cmd in &block.commands {
                content.push_str(&format!(
                    "Command: {}\nStatus: {}\nOutput:\n{}\n\n",
                    cmd.text,
                    cmd.status.display_text(),
                    cmd.output
                ));
            }
        }

        self.copy_to_clipboard(&content)?;
        self.last_copy_result = Some(Ok(CopyActionType::Block));
        Ok(())
    }

    /// Copy block by index
    pub fn copy_block_by_index(
        &mut self,
        block_idx: usize,
        action_type: CopyActionType,
    ) -> Result<(), String> {
        let block = self
            .blocks
            .get(block_idx)
            .ok_or_else(|| format!("Block index {} out of range", block_idx))?;

        match action_type {
            CopyActionType::Block => {
                let mut content = String::new();
                for cmd in &block.commands {
                    content.push_str(&format!(
                        "Command: {}\nStatus: {}\nOutput:\n{}\n\n",
                        cmd.text,
                        cmd.status.display_text(),
                        cmd.output
                    ));
                }
                self.copy_to_clipboard(&content)?;
            }
            CopyActionType::Command => {
                if let Some(cmd) = block.get_selected_command() {
                    self.copy_to_clipboard(&cmd.text)?;
                } else {
                    return Err("No command selected in block".to_string());
                }
            }
            CopyActionType::Output => {
                if let Some(cmd) = block.get_selected_command() {
                    self.copy_to_clipboard(&cmd.output)?;
                } else {
                    return Err("No command selected in block".to_string());
                }
            }
        }

        self.last_copy_result = Some(Ok(action_type));
        Ok(())
    }

    /// Internal method to copy text to clipboard
    fn copy_to_clipboard(&self, text: &str) -> Result<(), String> {
        // Check size limit (100 MB)
        const MAX_SIZE: usize = 100 * 1024 * 1024;
        if text.len() > MAX_SIZE {
            return Err(format!(
                "Content too large to copy: {} bytes (max: {} bytes)",
                text.len(),
                MAX_SIZE
            ));
        }

        // In a real implementation, this would use the clipboard module
        // For now, we just validate the content
        Ok(())
    }

    /// Get the last copy result
    pub fn get_last_copy_result(&self) -> Option<&Result<CopyActionType, String>> {
        self.last_copy_result.as_ref()
    }

    /// Clear the last copy result
    pub fn clear_copy_result(&mut self) {
        self.last_copy_result = None;
    }
}

impl Default for CommandBlocksWidget {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cmd(text: &str, status: CommandStatus) -> Command {
        let mut c = Command::new(text);
        c.status = status;
        c
    }

    #[test]
    fn status_texts() {
        let table = [
            (CommandStatus::Pending, "⏳ Pending", "pending"),
            (CommandStatus::Running, "⚙️  Running", "running"),
            (CommandStatus::Success, "✓ Success", "success"),
            (CommandStatus::Failed, "✗ Failed", "failed"),
            (CommandStatus::Cancelled, "⊘ Cancelled", "cancelled"),
        ];
        for (s, display, short) in table {
            assert_eq!(s.display_text(), display);
            assert_eq!(s.short_text(), short);
        }
    }

    #[test]
    fn command_lifecycle_success_and_failure() {
        let mut c = Command::new("ls");
        assert_eq!(c.text, "ls");
        assert_eq!(c.status, CommandStatus::Pending);
        assert!(!c.is_complete());
        assert!(c.duration_secs().is_none());

        c.start();
        assert_eq!(c.status, CommandStatus::Running);
        assert!(c.started_at.is_some());
        assert!(!c.is_complete());
        assert!(c.duration_secs().is_some());

        c.append_output("a\n");
        c.append_output("b\n");
        assert_eq!(c.output, "a\nb\n");

        c.complete(0);
        assert_eq!(c.status, CommandStatus::Success);
        assert_eq!(c.exit_code, Some(0));
        assert!(c.is_complete());

        let mut f = Command::new("false");
        f.start();
        f.complete(1);
        assert_eq!(f.status, CommandStatus::Failed);
        assert_eq!(f.exit_code, Some(1));
        assert!(f.is_complete());
    }

    #[test]
    fn command_cancel_and_fixed_durations() {
        let mut c = Command::new("sleep");
        c.cancel();
        assert_eq!(c.status, CommandStatus::Cancelled);
        assert!(c.finished_at.is_some());
        assert!(c.is_complete());
        assert!(c.duration_secs().is_none());

        c.started_at = Some(100);
        c.finished_at = Some(107);
        assert_eq!(c.duration_secs(), Some(7));
    }

    #[test]
    fn overall_status_priority() {
        let mut b = CommandBlock::new("id", "title");
        assert_eq!(b.id, "id");
        assert_eq!(b.title, "title");
        assert!(!b.collapsed);
        assert_eq!(b.overall_status(), CommandStatus::Pending);

        b.add_command(cmd("a", CommandStatus::Success));
        assert_eq!(b.overall_status(), CommandStatus::Success);
        b.add_command(cmd("b", CommandStatus::Cancelled));
        assert_eq!(b.overall_status(), CommandStatus::Cancelled);
        b.add_command(cmd("c", CommandStatus::Pending));
        assert_eq!(b.overall_status(), CommandStatus::Pending);
        b.add_command(cmd("d", CommandStatus::Failed));
        assert_eq!(b.overall_status(), CommandStatus::Failed);
        b.add_command(cmd("e", CommandStatus::Running));
        assert_eq!(b.overall_status(), CommandStatus::Running);
    }

    #[test]
    fn block_counts_and_durations() {
        let mut b = CommandBlock::new("id", "t");
        let mut done = cmd("a", CommandStatus::Success);
        done.started_at = Some(10);
        done.finished_at = Some(14);
        let mut done2 = cmd("b", CommandStatus::Failed);
        done2.started_at = Some(20);
        done2.finished_at = Some(23);
        b.add_command(done);
        b.add_command(done2);
        b.add_command(cmd("c", CommandStatus::Running));
        b.add_command(cmd("d", CommandStatus::Success));
        assert_eq!(b.success_count(), 2);
        assert_eq!(b.failed_count(), 1);
        assert_eq!(b.running_count(), 1);
        assert_eq!(b.total_duration_secs(), 7);
    }

    #[test]
    fn collapse_hides_commands() {
        let mut b = CommandBlock::new("id", "t");
        b.add_command(cmd("a", CommandStatus::Pending));
        b.add_command(cmd("b", CommandStatus::Pending));
        assert_eq!(b.visible_commands().len(), 2);
        b.toggle_collapsed();
        assert!(b.collapsed);
        assert!(b.visible_commands().is_empty());
        b.toggle_collapsed();
        assert_eq!(b.visible_commands().len(), 2);
    }

    #[test]
    fn command_selection_navigation() {
        let mut b = CommandBlock::new("id", "t");
        b.select_next_command();
        assert_eq!(b.selected_command, None);
        assert!(b.get_selected_command().is_none());
        assert!(b.get_selected_command_mut().is_none());

        b.add_command(cmd("a", CommandStatus::Pending));
        b.add_command(cmd("b", CommandStatus::Pending));
        b.select_next_command();
        assert_eq!(b.selected_command, Some(0));
        assert_eq!(b.get_selected_command().unwrap().text, "a");
        b.select_next_command();
        assert_eq!(b.selected_command, Some(1));
        b.select_next_command();
        assert_eq!(b.selected_command, Some(1));

        b.get_selected_command_mut().unwrap().append_output("x");
        assert_eq!(b.commands[1].output, "x");

        b.select_prev_command();
        assert_eq!(b.selected_command, Some(0));
        b.select_prev_command();
        assert_eq!(b.selected_command, None);
        b.select_prev_command();
        assert_eq!(b.selected_command, None);
    }

    #[test]
    fn widget_block_selection_and_totals() {
        let mut w = CommandBlocksWidget::default();
        w.select_next_block();
        assert_eq!(w.selected_block, None);
        assert!(w.get_selected_block().is_none());
        assert!(w.get_selected_block_mut().is_none());
        w.toggle_selected_block_collapsed();

        let mut b1 = CommandBlock::new("1", "one");
        b1.add_command(cmd("a", CommandStatus::Success));
        b1.add_command(cmd("b", CommandStatus::Failed));
        let mut b2 = CommandBlock::new("2", "two");
        b2.add_command(cmd("c", CommandStatus::Running));
        b2.add_command(cmd("d", CommandStatus::Success));
        w.add_block(b1);
        w.add_block(b2);

        assert_eq!(w.total_commands(), 4);
        assert_eq!(w.total_success(), 2);
        assert_eq!(w.total_failed(), 1);
        assert_eq!(w.total_running(), 1);

        w.select_next_block();
        assert_eq!(w.get_selected_block().unwrap().id, "1");
        w.select_next_block();
        assert_eq!(w.get_selected_block().unwrap().id, "2");
        w.select_next_block();
        assert_eq!(w.selected_block, Some(1));

        w.toggle_selected_block_collapsed();
        assert!(w.blocks[1].collapsed);
        assert!(!w.blocks[0].collapsed);

        w.select_prev_block();
        assert_eq!(w.selected_block, Some(0));
        w.select_prev_block();
        assert_eq!(w.selected_block, None);
        w.select_prev_block();
        assert_eq!(w.selected_block, None);

        w.scroll = 5;
        w.selected_block = Some(1);
        w.clear();
        assert!(w.blocks.is_empty());
        assert_eq!(w.selected_block, None);
        assert_eq!(w.scroll, 0);
        assert!(w.get_last_copy_result().is_none());
    }
}
