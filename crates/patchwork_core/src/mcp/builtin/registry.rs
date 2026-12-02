use std::sync::Arc;

use serde_json::{Value, json};

use crate::{Core, Error, board, chats, orchestration, quilts, vault};

pub(crate) struct ToolContext<'a> {
    pub(crate) core: &'a Arc<Core>,
    pub(crate) chat_id: &'a str,
}

pub(crate) trait BuiltinToolSet: Send + Sync {
    fn tools(&self, ctx: &ToolContext<'_>) -> Vec<Value>;
    fn handles(&self, tool: &str) -> bool;
    fn call(
        &self,
        ctx: &ToolContext<'_>,
        tool: &str,
        args: &Value,
        stopped: &dyn Fn() -> bool,
    ) -> Result<String, Error>;
}

pub(crate) struct BuiltinRegistry {
    providers: Vec<Box<dyn BuiltinToolSet>>,
}

impl Default for BuiltinRegistry {
    fn default() -> Self {
        Self {
            providers: vec![
                Box::new(VaultTools),
                Box::new(ChatTools),
                Box::new(BoardTools),
                Box::new(DelegateTools),
                Box::new(AndroidTools),
                Box::new(QuiltTools),
            ],
        }
    }
}

impl BuiltinRegistry {
    pub(crate) fn list(&self, core: &Arc<Core>, chat_id: &str) -> Vec<Value> {
        if core.is_dispatcher(chat_id) {
            return orchestration::capabilities::tools();
        }
        let ctx = ToolContext { core, chat_id };
        let mut tools = Vec::new();
        for provider in &self.providers {
            tools.extend(provider.tools(&ctx));
        }
        tools
    }

    pub(crate) fn call(
        &self,
        core: &Arc<Core>,
        chat_id: &str,
        tool: &str,
        args: &Value,
        stopped: &dyn Fn() -> bool,
    ) -> Result<String, Error> {
        if core.is_dispatcher(chat_id) {
            return core.run_capability(chat_id, tool, args, stopped);
        }
        let ctx = ToolContext { core, chat_id };
        for provider in &self.providers {
            if provider.handles(tool) {
                return provider.call(&ctx, tool, args, stopped);
            }
        }
        Err(format!("Patchwork has no tool {tool}").into())
    }
}

struct VaultTools;

impl BuiltinToolSet for VaultTools {
    fn tools(&self, _: &ToolContext<'_>) -> Vec<Value> {
        vec![json!({
            "name": vault::requests::TOOL,
            "description": vault::requests::DESCRIPTION,
            "inputSchema": vault::requests::input_schema(),
        })]
    }

    fn handles(&self, tool: &str) -> bool {
        tool == vault::requests::TOOL
    }

    fn call(
        &self,
        ctx: &ToolContext<'_>,
        _: &str,
        args: &Value,
        stopped: &dyn Fn() -> bool,
    ) -> Result<String, Error> {
        ctx.core
            .runner
            .request_secret(ctx.core, ctx.chat_id, args, stopped)
    }
}

struct ChatTools;

impl BuiltinToolSet for ChatTools {
    fn tools(&self, ctx: &ToolContext<'_>) -> Vec<Value> {
        ctx.core.chat_tools(ctx.chat_id)
    }

    fn handles(&self, tool: &str) -> bool {
        chats::tools::is_tool(tool)
    }

    fn call(
        &self,
        ctx: &ToolContext<'_>,
        tool: &str,
        args: &Value,
        stopped: &dyn Fn() -> bool,
    ) -> Result<String, Error> {
        ctx.core
            .runner
            .run_chat_tool(ctx.core, ctx.chat_id, tool, args, stopped)
    }
}

struct BoardTools;

impl BuiltinToolSet for BoardTools {
    fn tools(&self, ctx: &ToolContext<'_>) -> Vec<Value> {
        ctx.core.board_tools(ctx.chat_id)
    }

    fn handles(&self, tool: &str) -> bool {
        board::is_tool(tool)
    }

    fn call(
        &self,
        ctx: &ToolContext<'_>,
        tool: &str,
        args: &Value,
        _: &dyn Fn() -> bool,
    ) -> Result<String, Error> {
        ctx.core.run_board_tool(ctx.chat_id, tool, args)
    }
}

struct DelegateTools;

impl BuiltinToolSet for DelegateTools {
    fn tools(&self, ctx: &ToolContext<'_>) -> Vec<Value> {
        ctx.core.delegate_tools(ctx.chat_id)
    }

    fn handles(&self, tool: &str) -> bool {
        matches!(tool, chats::delegate::TOOL | chats::delegate::RESULT)
    }

    fn call(
        &self,
        ctx: &ToolContext<'_>,
        tool: &str,
        args: &Value,
        stopped: &dyn Fn() -> bool,
    ) -> Result<String, Error> {
        match tool {
            chats::delegate::TOOL => {
                ctx.core
                    .runner
                    .run_sub_agent(ctx.core, ctx.chat_id, args, stopped)
            }
            chats::delegate::RESULT => {
                ctx.core
                    .runner
                    .sub_agent_result(ctx.core, ctx.chat_id, args, stopped)
            }
            _ => Err(format!("Patchwork has no tool {tool}").into()),
        }
    }
}

struct AndroidTools;

impl BuiltinToolSet for AndroidTools {
    fn tools(&self, ctx: &ToolContext<'_>) -> Vec<Value> {
        ctx.core.android().tools(ctx.chat_id)
    }

    fn handles(&self, tool: &str) -> bool {
        tool.starts_with(crate::android::TOOL_PREFIX)
    }

    fn call(
        &self,
        ctx: &ToolContext<'_>,
        tool: &str,
        args: &Value,
        stopped: &dyn Fn() -> bool,
    ) -> Result<String, Error> {
        ctx.core.android().tool(ctx.chat_id, tool, args, stopped)
    }
}

struct QuiltTools;

impl BuiltinToolSet for QuiltTools {
    fn tools(&self, ctx: &ToolContext<'_>) -> Vec<Value> {
        ctx.core.quilt_tools(ctx.chat_id)
    }

    fn handles(&self, tool: &str) -> bool {
        tool == quilts::TOOL
    }

    fn call(
        &self,
        ctx: &ToolContext<'_>,
        _: &str,
        args: &Value,
        _: &dyn Fn() -> bool,
    ) -> Result<String, Error> {
        ctx.core.run_quilt_tool(ctx.chat_id, args)
    }
}
