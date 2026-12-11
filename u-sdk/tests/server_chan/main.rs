#![cfg(feature = "server_chan")]

use std::time::Duration;

use serde::Deserialize;
use u_sdk::server_chan::Client;

#[derive(Deserialize)]
struct Config {
    send_key: String,
}

impl Config {
    fn get_conf() -> Self {
        let file_str = std::fs::read_to_string("tests/server_chan/config.toml")
            .unwrap_or_else(|_| panic!("could not read tests/server_chan/config.toml"));
        toml::from_str(&file_str)
            .unwrap_or_else(|_| panic!("expected send_key in tests/server_chan/config.toml"))
    }
}

#[tokio::test]
#[ignore]
async fn server_chan_test() {
    let conf = Config::get_conf();
    let client = Client::builder()
        .send_key(&conf.send_key)
        .timeout(Duration::from_secs(10))
        .build()
        .expect("could not configure ServerChan Max client");
    let receipt = client
        .send_msg()
        .title("u-sdk ServerChan Max test")
        .description("ServerChan Max integration test")
        .short("u-sdk test notification")
        .tags(["tag1", "tag2"])
        .build()
        .send()
        .await
        .expect("ServerChan Max POST /v1/send failed");
    assert!(!receipt.message_id.is_empty());
}
