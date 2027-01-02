//! MCP 2025-06-18. Each translation owns its session so cancellation drops its process and stream.
use crate::config::AppConfig;
use crate::translate::{SendGuard, ABANDONED_TRANSLATION};
use serde_json::{json, Value};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStdout};
const VERSION: &str = "2025-06-18";
const MAX: usize = 2 * 1024 * 1024;
pub(crate) struct Session<'a> {
    transport: Transport<'a>,
    config: &'a AppConfig,
    before_send: SendGuard<'a>,
}
enum Transport<'a> {
    Http {
        client: &'a reqwest::Client,
        session: Option<String>,
    },
    Pipe {
        child: Box<Child>,
        out: BufReader<ChildStdout>,
        #[cfg(windows)]
        _job: std::os::windows::io::OwnedHandle,
    },
}
const CALL_ID: u32 = 100;

fn failure(stage: &str, error: String) -> String {
    if error == ABANDONED_TRANSLATION {
        error
    } else {
        format!("MCP {stage} · {error}")
    }
}

fn response(v: Value, id: &Value, delta: &mut impl FnMut(&str)) -> Result<Option<Value>, String> {
    if v["jsonrpc"] != "2.0" {
        return Err("无效的 MCP 消息".into());
    }
    // A progress message is status text. Only forward explicit text deltas
    // correlated with the progress token of the bound call.
    if *id == CALL_ID
        && v["method"] == "notifications/progress"
        && v["params"]["progressToken"] == CALL_ID
        && v.get("id").is_none()
    {
        if let Some(part) = v["params"]["delta"].as_str() {
            if !part.is_empty() {
                delta(part);
            }
        }
        return Ok(None);
    }
    if v.get("id") != Some(id) {
        return Ok(None);
    }
    if !v["error"].is_null() {
        return Err("MCP 服务返回协议错误".into());
    }
    v.get("result")
        .cloned()
        .map(Some)
        .ok_or_else(|| "MCP 响应缺少结果".into())
}
impl<'a> Session<'a> {
    pub(crate) async fn open(
        client: &'a reqwest::Client,
        c: &'a AppConfig,
        before_send: SendGuard<'a>,
    ) -> Result<Self, String> {
        crate::desktop::validate_service(c)?;
        if c.provider != crate::config::Provider::Mcp {
            return Err("请选择 MCP 服务".into());
        }
        let transport = if let Some(exe) = c.api_base_url.strip_prefix("stdio:") {
            let mut command = tokio::process::Command::new(exe);
            command.env_clear();
            for name in [
                "PATH",
                "SystemRoot",
                "WINDIR",
                "TMP",
                "TEMP",
                "TMPDIR",
                "LANG",
                "LC_ALL",
            ] {
                if let Some(value) = std::env::var_os(name) {
                    command.env(name, value);
                }
            }
            if !c.recipe.env_name.is_empty() {
                if !c
                    .recipe
                    .env_name
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '_')
                {
                    return Err("环境变量名无效".into());
                }
                if c.recipe
                    .env_name
                    .starts_with(|ch: char| ch.is_ascii_digit())
                {
                    return Err("环境变量名无效".into());
                }
                if !c.api_key.trim().is_empty() {
                    command.env(&c.recipe.env_name, c.api_key.trim());
                } else if let Some(value) = std::env::var_os(&c.recipe.env_name) {
                    command.env(&c.recipe.env_name, value);
                } else {
                    return Err("未找到已指定的环境变量".into());
                }
            }
            command
                .args(&c.recipe.args)
                .kill_on_drop(true)
                .stdin(std::process::Stdio::piped())
                .stdout(std::process::Stdio::piped())
                .stderr(std::process::Stdio::null());
            #[cfg(windows)]
            let (mut child, _job) = crate::mcp_job::spawn(&mut command)?;
            #[cfg(not(windows))]
            let mut child = command.spawn().map_err(|_| "无法启动已确认的 MCP 程序")?;
            let out = BufReader::new(child.stdout.take().ok_or("MCP 输出不可用")?);
            Transport::Pipe {
                child: Box::new(child),
                out,
                #[cfg(windows)]
                _job,
            }
        } else {
            Transport::Http {
                client,
                session: None,
            }
        };
        let mut session = Self {
            transport,
            config: c,
            before_send,
        };
        let init = json!({
            "protocolVersion":VERSION,
            "capabilities":{},
            "clientInfo":{"name":"Aura","version":env!("CARGO_PKG_VERSION")}
        });
        let hello = session
            .call(1, "initialize", init)
            .await
            .map_err(|e| failure("握手失败", e))?;
        if hello["protocolVersion"] != VERSION || !hello["capabilities"]["tools"].is_object() {
            return Err("MCP 协议版本或工具能力不兼容".into());
        }
        session
            .call(0, "notifications/initialized", json!({}))
            .await?;
        Ok(session)
    }
    async fn call(&mut self, id: u32, method: &str, params: Value) -> Result<Value, String> {
        self.exchange(id, method, params, &mut |_| {}).await
    }
    async fn exchange(
        &mut self,
        id: u32,
        method: &str,
        params: Value,
        delta: &mut impl FnMut(&str),
    ) -> Result<Value, String> {
        let mut msg = json!({"jsonrpc":"2.0","method":method,"params":params});
        let key = json!(id);
        if id != 0 {
            msg["id"] = key.clone()
        }
        // Discovery and pagination can take several round trips. The caller's
        // authorization and effective proxy must still hold at each write.
        let check = || {
            let allowed = match self.before_send {
                Some(check) => check(),
                None => crate::desktop::validate_service(self.config).is_ok(),
            };
            if allowed {
                Ok(())
            } else {
                Err(ABANDONED_TRANSLATION.to_owned())
            }
        };
        match &mut self.transport {
            Transport::Pipe { child, out, .. } => {
                let mut line = msg.to_string();
                line.push('\n');
                check()?;
                child
                    .stdin
                    .as_mut()
                    .ok_or("MCP 输入已关闭")?
                    .write_all(line.as_bytes())
                    .await
                    .map_err(|_| "无法发送 MCP 请求")?;
                if id == 0 {
                    return Ok(Value::Null);
                }
                let mut remaining = MAX;
                for _ in 0..4096 {
                    let mut line = String::new();
                    (&mut *out)
                        .take(remaining as u64)
                        .read_line(&mut line)
                        .await
                        .map_err(|_| "MCP 读取失败")?;
                    if line.is_empty() || !line.ends_with('\n') {
                        return Err("MCP 响应已断开或超限".into());
                    }
                    remaining -= line.len();
                    if let Some(v) = response(
                        serde_json::from_str(&line).map_err(|_| "无效的 MCP 消息")?,
                        &key,
                        delta,
                    )? {
                        return Ok(v);
                    }
                }
            }
            Transport::Http { client, session } => {
                let config = self.config;
                let mut req = client
                    .post(&config.api_base_url)
                    .json(&msg)
                    .header("Accept", "application/json, text/event-stream")
                    .header("MCP-Protocol-Version", VERSION);
                if let Some(token) = session.as_ref() {
                    req = req.header("Mcp-Session-Id", token)
                }
                if !config.api_key.is_empty() {
                    req = req.bearer_auth(&config.api_key)
                }
                check()?;
                let mut res = req
                    .send()
                    .await
                    .map_err(|e| crate::translate::describe_transport_error(&e, Some(config)))?;
                if !res.status().is_success() {
                    return Err(format!(
                        "MCP {method} · {}",
                        crate::readiness::provider_http_error_message(res.status())
                    ));
                }
                if let Some(value) = res
                    .headers()
                    .get("mcp-session-id")
                    .and_then(|s| s.to_str().ok())
                {
                    if value.is_empty()
                        || value.len() > 1024
                        || session.as_ref().is_some_and(|old| old != value)
                    {
                        return Err("MCP 会话标识无效".into());
                    }
                    if id == 1 {
                        *session = Some(value.to_owned());
                    }
                }
                if id == 0 {
                    return Ok(Value::Null);
                }
                let sse = res
                    .headers()
                    .get("content-type")
                    .and_then(|s| s.to_str().ok())
                    .is_some_and(|s| s.to_ascii_lowercase().starts_with("text/event-stream"));
                let mut data = Vec::new();
                let mut event = Vec::new();
                let mut total = 0;
                while let Some(part) = res
                    .chunk()
                    .await
                    .inspect_err(|e| crate::diagnostics::service_failure(e, None))
                    .map_err(|_| "MCP 响应中断")?
                {
                    total += part.len();
                    if total > MAX {
                        return Err("MCP 响应超限".into());
                    }
                    data.extend_from_slice(&part);
                    if !sse {
                        continue;
                    }
                    let mut consumed = 0;
                    for line in data.split_inclusive(|b| *b == b'\n') {
                        let Some(raw) = line.strip_suffix(b"\n") else {
                            break;
                        };
                        consumed += line.len();
                        let raw = raw.strip_suffix(b"\r").unwrap_or(raw);
                        if let Some(field) = raw.strip_prefix(b"data:") {
                            event.extend_from_slice(field);
                            event.push(b'\n');
                        } else if raw.is_empty() && !event.is_empty() {
                            let msg =
                                serde_json::from_slice(&event).map_err(|_| "MCP 流式消息无效")?;
                            event.clear();
                            if let Some(value) = response(msg, &key, delta)? {
                                return Ok(value);
                            }
                        }
                    }
                    data.drain(..consumed);
                }
                if !sse {
                    if let Some(v) = response(
                        serde_json::from_slice(&data).map_err(|_| "MCP 响应格式错误")?,
                        &key,
                        delta,
                    )? {
                        return Ok(v);
                    }
                }
            }
        }
        Err("MCP 未返回对应请求的结果".into())
    }
    async fn tools(&mut self) -> Result<Vec<Value>, String> {
        let mut tools = Vec::new();
        let mut params = json!({});
        let mut cursors = std::collections::HashSet::new();
        let mut names = std::collections::HashSet::new();
        for id in 2..34 {
            let list = self
                .call(id, "tools/list", params)
                .await
                .map_err(|e| failure("工具发现失败", e))?;
            for t in list["tools"].as_array().ok_or("MCP 工具发现失败")? {
                let Some(name) = t["name"].as_str().filter(|n| !n.trim().is_empty()) else {
                    continue;
                };
                if !names.insert(name.to_owned()) {
                    return Err("MCP 工具名称重复".into());
                }
                if names.len() > 4096 {
                    return Err("MCP 工具列表超限".into());
                }
                tools.push(t.clone());
            }
            let Some(cursor) = list["nextCursor"].as_str().filter(|s| !s.is_empty()) else {
                return Ok(tools);
            };
            if !cursors.insert(cursor.to_owned()) {
                return Err("MCP 工具分页重复".into());
            }
            params = json!({"cursor":cursor});
        }
        Err("MCP 工具分页超限".into())
    }
}

fn language_tag(language: &str) -> Option<&'static str> {
    Some(match language {
        "Chinese" => "zh",
        "English" => "en",
        "Japanese" => "ja",
        "Korean" => "ko",
        "French" => "fr",
        "German" => "de",
        "Spanish" => "es",
        "Russian" => "ru",
        "Arabic" => "ar",
        "Portuguese" => "pt",
        _ => return None,
    })
}

fn argument_value<'a>(field: &Value, name: &str, value: &'a str) -> Result<&'a str, &'static str> {
    let Some(allowed) = field.get("enum") else {
        return Ok(value);
    };
    let values = allowed.as_array().ok_or("工具参数枚举无效")?;
    if values.iter().any(|item| item == value) {
        return Ok(value);
    }
    if matches!(name, "text" | "instructions") {
        return Err("工具不支持本次翻译参数");
    }
    language_tag(value)
        .filter(|tag| values.iter().any(|item| item == tag))
        .ok_or("MCP 工具不支持当前语言，请更换语言或工具")
}

fn arguments(
    tool: &Value,
    text: &str,
    source: &str,
    target: &str,
    instructions: &str,
) -> Result<Value, String> {
    let schema = &tool["inputSchema"];
    if schema["type"] != "object" || !schema["properties"]["text"].is_object() {
        return Err("工具缺少 text 参数".into());
    }
    let mut args = json!({});
    for (k, v) in [
        ("text", text),
        ("source_lang", source),
        ("source", source),
        ("sourceLanguage", source),
        ("source_language", source),
        ("target_lang", target),
        ("target", target),
        ("targetLanguage", target),
        ("target_language", target),
        ("instructions", instructions),
    ] {
        let field = &schema["properties"][k];
        if field.is_object() && (field["type"].is_null() || field["type"] == "string") {
            args[k] = json!(argument_value(field, k, v)?);
        }
    }
    if let Some(required) = schema.get("required") {
        for field in required.as_array().ok_or("工具必填字段无效")? {
            if field.as_str().is_none_or(|k| args.get(k).is_none()) {
                return Err("工具需要额外的必填参数，无法直接翻译".into());
            }
        }
    }
    if args.get("text").is_none() {
        return Err("工具的 text 必须是字符串".into());
    }
    Ok(args)
}

pub(crate) async fn discover(
    client: &reqwest::Client,
    c: &AppConfig,
) -> Result<Vec<String>, String> {
    tokio::time::timeout(
        std::time::Duration::from_secs(crate::desktop::timeout(&c.recipe)),
        async {
            let tools: Vec<_> = Session::open(client, c, None)
                .await?
                .tools()
                .await?
                .iter()
                .filter(|t| arguments(t, "", &c.source_lang, &c.target_lang, "").is_ok())
                .filter_map(|t| t["name"].as_str().map(str::to_owned))
                .collect();
            if tools.is_empty() {
                return Err("未发现参数兼容的翻译工具，请检查语言、text 和必填字段".into());
            }
            Ok(tools)
        },
    )
    .await
    .map_err(|_| "MCP 初始化或工具发现超时")?
}
impl Session<'_> {
    pub(crate) async fn translate(
        mut self,
        text: &str,
        source: &str,
        target: &str,
        instructions: &str,
        mut emit: impl FnMut(&str),
    ) -> Result<String, String> {
        let tools = self.tools().await?;
        let c = self.config;
        let t = tools
            .iter()
            .find(|t| t["name"] == c.model)
            .ok_or("找不到绑定工具，请重新选择")?;
        let args = arguments(t, text, source, target, instructions)?;
        let mut partial = String::new();
        let result = self
            .exchange(
                CALL_ID,
                "tools/call",
                json!({"name":c.model,"arguments":args,"_meta":{"progressToken":CALL_ID}}),
                &mut |part| {
                    partial.push_str(part);
                    emit(part);
                },
            )
            .await
            .map_err(|e| failure("工具调用失败", e))?;
        if result["isError"] == true {
            return Err("MCP 翻译工具调用失败".into());
        }
        let structured = &result["structuredContent"];
        let full = structured["translation"]
            .as_str()
            .or_else(|| structured["text"].as_str())
            .map(str::to_owned)
            .unwrap_or_else(|| {
                result["content"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter(|v| v["type"] == "text")
                    .filter_map(|v| v["text"].as_str())
                    .collect::<Vec<_>>()
                    .join("\n")
            });
        if full.trim().is_empty() {
            return Err("MCP 未返回译文".into());
        }
        let suffix = full
            .strip_prefix(&partial)
            .ok_or("MCP 增量与最终结果不一致")?;
        if !suffix.is_empty() {
            emit(suffix);
        }
        Ok(full)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Provider;
    use wiremock::{
        matchers::{body_partial_json, header, method},
        Mock, MockServer, ResponseTemplate,
    };

    fn config(base: String) -> AppConfig {
        let mut c = AppConfig {
            provider: Provider::Mcp,
            api_base_url: base.clone(),
            model: "translate".into(),
            api_key: "test-key".into(),
            ..Default::default()
        };
        c.recipe.approved = base;
        c
    }

    fn client() -> reqwest::Client {
        reqwest::Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .unwrap()
    }

    async fn translate(
        client: &reqwest::Client,
        config: &AppConfig,
        text: &str,
        source: &str,
        target: &str,
        instructions: &str,
        emit: impl FnMut(&str),
    ) -> Result<String, String> {
        Session::open(client, config, None)
            .await?
            .translate(text, source, target, instructions, emit)
            .await
    }

    async fn mock(server: &MockServer, name: &str, id: Option<u32>, response: ResponseTemplate) {
        let mut body = json!({"jsonrpc":"2.0","method":name});
        if let Some(id) = id {
            body["id"] = json!(id);
        }
        let mut m = Mock::given(method("POST"))
            .and(header("authorization", "Bearer test-key"))
            .and(body_partial_json(body));
        if name != "initialize" {
            m = m
                .and(header("mcp-session-id", "test-session"))
                .and(header("mcp-protocol-version", VERSION));
        }
        m.respond_with(response).expect(1).mount(server).await;
    }

    fn rpc(id: u32, result: Value) -> ResponseTemplate {
        ResponseTemplate::new(200).set_body_json(json!({"jsonrpc":"2.0","id":id,"result":result}))
    }

    async fn initialize(server: &MockServer) {
        mock(
            server,
            "initialize",
            Some(1),
            rpc(
                1,
                json!({"protocolVersion":VERSION,"capabilities":{"tools":{}}}),
            )
            .insert_header("mcp-session-id", "test-session"),
        )
        .await;
        mock(
            server,
            "notifications/initialized",
            None,
            ResponseTemplate::new(202),
        )
        .await;
    }

    fn tool() -> Value {
        json!({"name":"translate","inputSchema":{"type":"object","properties":{"text":{"type":"string"},"target_lang":{"type":"string"}},"required":["text","target_lang"]}})
    }

    async fn language_enum_server() -> MockServer {
        let server = MockServer::start().await;
        initialize(&server).await;
        let mut t = tool();
        let fields = &mut t["inputSchema"]["properties"];
        fields["target_lang"]["enum"] = json!(["en", "zh"]);
        fields["sourceLanguage"] = json!({"type":"string", "enum":["en"]});
        mock(&server, "tools/list", Some(2), rpc(2, json!({"tools":[t]}))).await;
        server
    }

    #[tokio::test]
    async fn language_enums_constrain_discovery() {
        for target in ["Chinese", "French"] {
            let server = language_enum_server().await;
            let mut c = config(server.uri());
            c.source_lang = "English".into();
            c.target_lang = target.into();
            let tools = discover(&client(), &c).await;
            if target == "Chinese" {
                assert_eq!(tools.unwrap(), ["translate"]);
            } else {
                assert!(tools.unwrap_err().contains("语言"));
            }
            assert_eq!(server.received_requests().await.unwrap().len(), 3);
        }
    }

    #[tokio::test]
    async fn language_enums_constrain_http_calls_after_discovery() {
        for target in ["Chinese", "French"] {
            let server = language_enum_server().await;
            if target == "Chinese" {
                mock(
                    &server,
                    "tools/call",
                    Some(CALL_ID),
                    rpc(CALL_ID, json!({"structuredContent":{"translation":"你好"}})),
                )
                .await;
            }
            let c = config(server.uri());
            let result = translate(&client(), &c, "hello", "English", target, "", |_| {}).await;
            let requests = server.received_requests().await.unwrap();
            if target == "Chinese" {
                assert_eq!(result.unwrap(), "你好");
                assert_eq!(requests.len(), 4);
                assert_eq!(
                    requests[3].body_json::<Value>().unwrap()["params"]["arguments"],
                    json!({"text":"hello","sourceLanguage":"en","target_lang":"zh"})
                );
            } else {
                assert_eq!(requests.len(), 3);
                assert!(result.unwrap_err().contains("语言"));
            }
        }
    }

    #[tokio::test]
    async fn stdio_language_enums_use_declared_values_and_reject_unknown_languages() {
        let mut c = config("stdio:node".into());
        c.recipe.args = vec![
            "-e".into(),
            r#"
require('node:readline').createInterface({input:process.stdin}).on('line',line=>{
  const {method,id,params}=JSON.parse(line);
  if(method==='notifications/initialized')return;
  const properties={text:{type:'string'},target:{type:'string',enum:['en','zh']}};
  const result=method==='initialize'?{protocolVersion:params.protocolVersion,capabilities:{tools:{}}}:
    method==='tools/list'?{tools:[{name:'translate',inputSchema:{type:'object',properties}}]}:
    {structuredContent:{translation:params.arguments.target}};
  console.log(JSON.stringify({jsonrpc:'2.0',id,result}));
});
"#.into(),
        ];
        let client = client();
        let call = |target| translate(&client, &c, "sample", "auto", target, "", |_| {});
        assert_eq!(call("Chinese").await.unwrap(), "zh");
        assert!(call("French").await.unwrap_err().contains("语言"));
    }

    #[tokio::test]
    async fn http_session_pagination_and_sse_preserve_exact_translation() {
        let server = MockServer::start().await;
        initialize(&server).await;
        mock(
            &server,
            "tools/list",
            Some(2),
            rpc(2, json!({"tools":[],"nextCursor":"more"})),
        )
        .await;
        mock(
            &server,
            "tools/list",
            Some(3),
            rpc(3, json!({"tools":[tool()]})),
        )
        .await;
        let data=concat!(
            ": ping\r\n\r\n",
            "data: {\"jsonrpc\":\"2.0\",\"method\":\"notifications/progress\",\"params\":{\"progressToken\":100,\"message\":\"status\"}}\n\n",
            "data: {\"jsonrpc\":\"2.0\",\"method\":\"notifications/progress\",\"params\":{\"progressToken\":100,\"delta\":\"你\"}}\n\n",
            "data: {\"jsonrpc\":\"2.0\",\"id\":100,\r\ndata: \"result\":{\"structuredContent\":{\"translation\":\"你好\"}}}\r\n\r\n"
        );
        mock(
            &server,
            "tools/call",
            Some(CALL_ID),
            ResponseTemplate::new(200).set_body_raw(data, "text/event-stream"),
        )
        .await;
        let mut parts = Vec::new();
        let result = translate(
            &client(),
            &config(server.uri()),
            "hello",
            "auto",
            "Chinese",
            "hidden",
            |s| parts.push(s.to_owned()),
        )
        .await
        .unwrap();
        assert_eq!(result, "你好");
        assert_eq!(parts, ["你", "好"]);
        let reqs = server.received_requests().await.unwrap();
        assert_eq!(reqs.len(), 5);
        assert!(reqs[1].body_json::<Value>().unwrap().get("id").is_none());
        assert_eq!(
            reqs[3].body_json::<Value>().unwrap()["params"]["cursor"],
            "more"
        );
        assert_eq!(
            reqs[4].body_json::<Value>().unwrap()["params"]["arguments"],
            json!({"text":"hello","target_lang":"Chinese"})
        );
    }

    #[tokio::test]
    async fn pending_credential_stops_an_open_session_even_with_a_loaded_key() {
        let server = MockServer::start().await;
        initialize(&server).await;
        let http = client();
        let c = config(server.uri());
        let session = Session::open(&http, &c, None).await.unwrap();
        let mut draft = c.clone();
        draft.api_key = "pending-test-key".into();
        let pending = crate::secrets::stage_api_key(&mut draft, &c)
            .unwrap()
            .unwrap();
        let result = session
            .translate("hello", "auto", "Chinese", "", |_| {})
            .await;
        pending.rollback(true).unwrap();
        assert_eq!(server.received_requests().await.unwrap().len(), 2);
        assert_eq!(result.unwrap_err(), ABANDONED_TRANSLATION);
    }

    #[tokio::test]
    async fn unapproved_and_local_only_never_initialize() {
        let server = MockServer::start().await;
        let mut c = config(server.uri());
        c.desktop.local_only = true;
        assert!(discover(&client(), &c).await.is_err());
        c.desktop.local_only = false;
        c.recipe.approved.clear();
        assert!(discover(&client(), &c).await.is_err());
        assert!(server.received_requests().await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn required_unknown_field_prevents_call() {
        let server = MockServer::start().await;
        initialize(&server).await;
        let mut t = tool();
        t["inputSchema"]["required"] = json!(["password"]);
        mock(&server, "tools/list", Some(2), rpc(2, json!({"tools":[t]}))).await;
        let err = translate(
            &client(),
            &config(server.uri()),
            "private",
            "auto",
            "Chinese",
            "",
            |_| panic!(),
        )
        .await
        .unwrap_err();
        assert!(err.contains("必填"));
        assert_eq!(server.received_requests().await.unwrap().len(), 3);
    }

    #[tokio::test]
    async fn server_errors_never_echo_remote_details() {
        let server = MockServer::start().await;
        mock(
            &server,
            "initialize",
            Some(1),
            ResponseTemplate::new(200).set_body_json(
                json!({"jsonrpc":"2.0","id":1,"error":{"code":-1,"message":"sensitive"}}),
            ),
        )
        .await;
        let err = discover(&client(), &config(server.uri()))
            .await
            .unwrap_err();
        assert!(err.contains("握手") && !err.contains("sensitive"));
    }

    #[tokio::test]
    async fn approved_http_discovery_after_stdio_does_not_inherit_a_key() {
        let server = MockServer::start().await;
        for (name, response) in [
            (
                "initialize",
                rpc(
                    1,
                    json!({"protocolVersion":VERSION,"capabilities":{"tools":{}}}),
                ),
            ),
            ("notifications/initialized", ResponseTemplate::new(202)),
            ("tools/list", rpc(2, json!({"tools":[tool()]}))),
        ] {
            Mock::given(body_partial_json(json!({"method":name})))
                .respond_with(response)
                .expect(1)
                .mount(&server)
                .await;
        }
        let mut saved = config("stdio:node".into());
        saved.recipe.env_name = "TEST_TOKEN".into();
        let mut http = config(server.uri());
        http.api_key.clear();
        let tools = crate::desktop::discover(http, &saved).await.unwrap();
        assert_eq!(tools, ["translate"]);
        let requests = server.received_requests().await.unwrap();
        assert_eq!(requests.len(), 3);
        assert!(requests
            .iter()
            .all(|r| !r.headers.contains_key("authorization")));
    }

    #[tokio::test]
    async fn stdio_uses_an_environment_reference_only_for_the_approved_key_source() {
        let mut c = config("stdio:node".into());
        c.api_key.clear();
        c.recipe.env_name = "CARGO_PKG_NAME".into();
        c.recipe.args = vec![
            "-e".into(),
            r#"
require('node:readline').createInterface({input:process.stdin}).on('line',line=>{
  const {method,id,params}=JSON.parse(line);
  if(method==='notifications/initialized')return;
  const result=method==='initialize'?{protocolVersion:params.protocolVersion,capabilities:{tools:{}}}:
    {tools:[{name:process.env.CARGO_PKG_NAME,inputSchema:{type:'object',properties:{text:{type:'string'}}}}]};
  console.log(JSON.stringify({jsonrpc:'2.0',id,result}));
});
"#.into(),
        ];
        let mut wire = serde_json::to_value(&c).unwrap();
        wire["recipe"]["stdio_approval"] = json!({
            "command":c.api_base_url, "args":c.recipe.args, "env_name":c.recipe.env_name,
            "use_api_key":true
        });
        let missing_key = serde_json::from_value(wire.clone()).unwrap();
        assert!(crate::desktop::discover(missing_key, &c).await.is_err());
        wire["recipe"]["stdio_approval"]["use_api_key"] = false.into();
        let from_env = serde_json::from_value(wire).unwrap();
        assert_eq!(
            crate::desktop::discover(from_env, &c).await.unwrap(),
            [env!("CARGO_PKG_NAME")]
        );
    }

    #[tokio::test]
    #[cfg(windows)]
    async fn runtime_cancel_during_stdio_handshake_reaps_the_process_tree() {
        use crate::translate::{Intent, TranslationErrorPayload, TranslationEventSink};
        use windows::Win32::{
            Foundation::{CloseHandle, WAIT_OBJECT_0, WAIT_TIMEOUT},
            System::Threading::{OpenProcess, WaitForSingleObject, PROCESS_SYNCHRONIZE},
        };
        struct Silent;
        impl TranslationEventSink for Silent {
            fn emit_done(&mut self, _: u64) {}
            fn emit_chunk(&mut self, _: u64, _: String) {
                panic!("unexpected chunk")
            }
            fn emit_retry(&mut self, _: u64, _: u8) {
                panic!("unexpected retry")
            }
            fn emit_error(&mut self, _: TranslationErrorPayload) {
                panic!("expected cancellation")
            }
        }
        let dir = crate::config::TestDirectory::new();
        let marker = dir.0.join("tree");
        let mut config = config("stdio:node".into());
        config.recipe.args = vec![
            "-e".into(),
            r#"
          process.stdin.once('data',()=>{
            const child=require('node:child_process').spawn(process.execPath,
              ['-e','console.log(process.pid);setTimeout(()=>{},12000)'],
              {detached:true,stdio:['ignore','pipe','ignore'],windowsHide:true})
            child.stdout.once('data',line=>{
              const fs=require('node:fs'),p=process.argv[1]
              fs.writeFileSync(p+'.tmp',process.pid+' '+String(line).trim())
              fs.renameSync(p+'.tmp',p)
            })
          })
        "#
            .into(),
            marker.to_string_lossy().into(),
        ];
        config.recipe.stdio_approval=Some(serde_json::from_value(json!({
            "command":config.api_base_url,"args":config.recipe.args,"env_name":"","use_api_key":true
        })).unwrap());
        let runtime = crate::Runtime::isolated().unwrap();
        let registry = crate::request::CancellationRegistry::default();
        let (registration, signal) = registry.register(7).unwrap();
        let (tx, rx) = tokio::sync::oneshot::channel();
        runtime
            .submit(
                signal,
                Intent {
                    config,
                    text: "test".into(),
                    source_lang: "auto".into(),
                    target_lang: "Chinese".into(),
                    automatic: false,
                },
                Silent,
                || true,
                move |r| {
                    let _ = tx.send(r);
                },
            )
            .unwrap();
        let pids = tokio::time::timeout(std::time::Duration::from_secs(6), async {
            loop {
                if let Ok(ids) = std::fs::read_to_string(&marker) {
                    break ids;
                }
                tokio::time::sleep(std::time::Duration::from_millis(10)).await
            }
        })
        .await
        .unwrap();
        let processes = pids
            .split_whitespace()
            .map(|s| unsafe {
                OpenProcess(PROCESS_SYNCHRONIZE, false, s.parse().unwrap()).unwrap()
            })
            .collect::<Vec<_>>();
        assert_eq!(processes.len(), 2);
        for p in &processes {
            assert_eq!(unsafe { WaitForSingleObject(*p, 0) }, WAIT_TIMEOUT)
        }
        registry.cancel(7);
        let done = tokio::time::timeout(std::time::Duration::from_secs(2), rx)
            .await
            .unwrap()
            .unwrap()
            .unwrap();
        assert!(done.cancelled && !registration.claim_history());
        for p in processes {
            let exit = unsafe { WaitForSingleObject(p, 2000) };
            unsafe { CloseHandle(p).unwrap() };
            assert_eq!(exit, WAIT_OBJECT_0);
        }
    }
    #[tokio::test]
    #[cfg(windows)]
    async fn closing_stdio_session_terminates_wrapper_descendants() {
        use windows::Win32::{
            Foundation::{CloseHandle, WAIT_OBJECT_0, WAIT_TIMEOUT},
            System::Threading::{OpenProcess, WaitForSingleObject, PROCESS_SYNCHRONIZE},
        };
        let dir = crate::config::TestDirectory::new();
        let marker = dir.0.join("child.txt");
        let mut c = config("stdio:node".into());
        c.recipe.args = vec!["-e".into(), r#"
            const child = require('node:child_process').spawn(process.execPath,
                ['-e', 'console.log(process.pid);setTimeout(()=>{}, 8000)'],
                {detached:true, stdio:['ignore','pipe','ignore'], windowsHide:true});
            const ready = new Promise(resolve => child.stdout.once('data', line => {
                require('node:fs').writeFileSync(process.argv[1], String(line).trim());
                resolve();
            }));
            require('node:readline').createInterface({input:process.stdin}).on('line', async line => {
                await ready;
                const {method,id,params} = JSON.parse(line);
                if (method === 'initialize') console.log(JSON.stringify({jsonrpc:'2.0',id,
                    result:{protocolVersion:params.protocolVersion, capabilities:{tools:{}}}}));
            });
        "#.into(), marker.to_string_lossy().into()];
        let http = client();
        let session = tokio::time::timeout(
            std::time::Duration::from_secs(8),
            Session::open(&http, &c, None),
        )
        .await
        .unwrap()
        .unwrap();
        let pid = std::fs::read_to_string(marker).unwrap().parse().unwrap();
        unsafe {
            let process = OpenProcess(PROCESS_SYNCHRONIZE, false, pid).unwrap();
            assert_eq!(WaitForSingleObject(process, 0), WAIT_TIMEOUT);
            drop(session);
            let exited = WaitForSingleObject(process, 2000);
            let _ = CloseHandle(process);
            assert_eq!(
                exited, WAIT_OBJECT_0,
                "MCP grandchild survived session drop"
            );
        }
    }

    #[tokio::test]
    async fn stdio_command_uses_only_declared_credentials_and_returns_full_text() {
        let mut c = config("stdio:node".into());
        c.recipe.env_name = "AURA_SYNTHETIC_KEY".into();
        c.recipe.args=vec!["-e".into(),r#"
const readline = require('node:readline');
if (process.env.AURA_SYNTHETIC_KEY !== 'test-key' || process.env.CARGO_MANIFEST_DIR) process.exit(2);
const methods=['initialize','notifications/initialized','tools/list','tools/call'];
readline.createInterface({input:process.stdin}).on('line',line=>{
  const {method,id,params}=JSON.parse(line);
  if(method!==methods.shift())process.exit(3);
  if(method==='notifications/initialized')return;
  const result=method==='initialize'?{protocolVersion:params.protocolVersion,capabilities:{tools:{}}}:
    method==='tools/list'?{tools:[{name:'translate',inputSchema:{type:'object',properties:{text:{type:'string'}}}}]}:
    {content:[{type:'text',text:params.arguments.text.toUpperCase()}]};
  console.log(JSON.stringify({jsonrpc:'2.0',id,result}));
});
"#.into()];
        let mut parts = Vec::new();
        let actual = tokio::time::timeout(
            std::time::Duration::from_secs(10),
            translate(&client(), &c, "hello", "auto", "Chinese", "", |part| {
                parts.push(part.to_owned())
            }),
        )
        .await
        .unwrap()
        .unwrap();
        assert_eq!(actual, "HELLO");
        assert_eq!(parts, ["HELLO"]);
    }
}
