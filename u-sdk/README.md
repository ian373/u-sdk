# 介绍

sdk包含有以下应用部分功能：

- [阿里云邮件服务(email)](https://help.aliyun.com/zh/direct-mail/api-dm-2015-11-23-overview)
- [阿里云对象存储(oss)](https://help.aliyun.com/zh/oss/developer-reference/list-of-operations-by-function)
- [阿里云机器翻译(translate)](https://help.aliyun.com/zh/machine-translation/developer-reference/api-alimt-2018-10-12-dir/)
- [阿里云sts](https://help.aliyun.com/zh/ram/developer-reference/api-reference-5/)
- [Server 酱 Max（server_chan）](https://doc.max.ft07.com/)
- [deepseek](https://api-docs.deepseek.com/zh-cn/api/deepseek-api/)

# 了解如何使用

在项目的[u-sdk/u-sdk/tests/](https://github.com/ian373/u-sdk/tree/main/u-sdk/tests)下有各个模块的测试用例，同时也是各个模块的使用示例。

各个请求的参数内容和定义，请查看对应模块的官方API文档。

## Server 酱 Max

启用 `server_chan` feature，并从应用配置或环境变量读取 Max SendKey。
`Client::builder()` 的 `send_key` 必填。省略 `timeout` 时，该客户端的每次推送请求默认使用 5 秒总超时。

```rust,no_run
# #[cfg(feature = "server_chan")]
async fn send_backup_notification(send_key: &str) -> Result<String, u_sdk::server_chan::Error> {
    use std::time::Duration;
    use u_sdk::server_chan::Client;

    let client = Client::builder()
        .send_key(send_key)
        .timeout(Duration::from_secs(20))
        .build()?;
    let receipt = client
        .send_msg()
        .title("备份完成")
        .description("数据库备份通过校验")
        .tags(["备份", "生产"])
        .build()
        .send()
        .await?;
    Ok(receipt.message_id)
}
```

手动实发时，在 `u-sdk` crate 目录下把 `tests/server_chan/config.sample.toml` 复制为 `tests/server_chan/config.toml`，填入 Max SendKey 后运行下列命令。

```bash
cargo nextest run --features server_chan --test server_chan --run-ignored=all server_chan_test
```
