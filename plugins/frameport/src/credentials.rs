// Keep the verified username, host key and password together in one Keychain item.
// The webview gets only a public profile, including after reloading the window.
use super::Result;
use base64::{engine::general_purpose::STANDARD_NO_PAD, Engine};
use security_framework::passwords::{
    delete_generic_password, generic_password, set_generic_password, PasswordOptions,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::net::Ipv4Addr;

const SERVICE: &str = "app.frameport.desktop.camera";
const ACCOUNT: &str = "Sony Wi-Fi";
const NOT_FOUND: i32 = -25300;

#[derive(Serialize, Deserialize, PartialEq)]
pub struct Login {
    host: String,
    user: String,
    fingerprint: String,
    password: String,
}

impl Login {
    pub fn parse(data: Value) -> Result<Self> {
        let mut entry: Self = serde_json::from_value(data).map_err(|_| "相机登录信息不完整")?;
        let ip: Ipv4Addr = entry
            .host
            .parse()
            .map_err(|_| "请输入相机的局域网 IPv4 地址")?;
        if !(ip.is_private() || ip.is_link_local()) || entry.user.trim().is_empty() {
            return Err("请检查用户名和局域网地址".into());
        }
        let raw = entry.fingerprint.split_whitespace().collect::<String>();
        let raw = raw
            .strip_prefix("SHA256:")
            .unwrap_or(&raw)
            .trim_end_matches('=');
        if !matches!(STANDARD_NO_PAD.decode(raw),Ok(bytes) if bytes.len()==32) {
            return Err("相机指纹格式不正确，请填写完整的 SHA256 指纹".into());
        }
        entry.fingerprint = raw.to_owned();
        Ok(entry)
    }
    pub fn public(&self) -> Value {
        json!({"host":self.host,"user":self.user,"fingerprint":self.fingerprint})
    }
    pub fn for_bridge(&self) -> Value {
        let mut data = self.public();
        data["password"] = json!(self.password);
        data["op"] = json!("connect");
        data
    }
    fn reuse(&mut self, other: Option<Self>) -> Result<()> {
        let saved = other.ok_or("未找到已保存的密码，请重新输入")?;
        if self.fingerprint != saved.fingerprint || self.user != saved.user {
            return Err("用户名或相机指纹已改变，请重新输入密码".into());
        }
        self.password = saved.password;
        Ok(())
    }
    pub fn resolve(&mut self) -> Result<()> {
        if self.password.is_empty() {
            self.reuse(read()?)?
        }
        Ok(())
    }
    pub fn save(&self) -> Result<()> {
        if self.password.is_empty() {
            return Err("未写入钥匙串".into());
        }
        set_generic_password(SERVICE, ACCOUNT, &serde_json::to_vec(self)?)
            .map_err(|e| format!("无法保存到 macOS 钥匙串（{}）", e.code()))?;
        if read()?.as_ref() != Some(self) {
            return Err("钥匙串回读验证失败".into());
        }
        Ok(())
    }
}
fn read() -> Result<Option<Login>> {
    match generic_password(PasswordOptions::new_generic_password(SERVICE, ACCOUNT)) {
        Ok(bytes) => Ok(Some(
            serde_json::from_slice(&bytes).map_err(|_| "相机凭据已损坏，请重新保存")?,
        )),
        Err(e) if e.code() == NOT_FOUND => Ok(None),
        Err(e) => Err(format!("无法读取 macOS 钥匙串（{}），可手动输入密码", e.code()).into()),
    }
}
pub fn profile() -> Result<Value> {
    Ok(read()?.map(|login| login.public()).unwrap_or(Value::Null))
}
pub fn forget() -> Result<Value> {
    match delete_generic_password(SERVICE, ACCOUNT) {
        Ok(()) => Ok(Value::Null),
        Err(e) if e.code() == NOT_FOUND => Ok(Value::Null),
        Err(e) => Err(format!("无法移除存储的凭据（{}）", e.code()).into()),
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn credentials_stay_bound_to_identity() -> Result<()> {
        let make = |id: u8| {
            Login::parse(
                json!({"host":"192.168.1.1","user":"fixture","fingerprint":format!("SHA256:{}=",STANDARD_NO_PAD.encode([id;32])),"password":"sample"}),
            )
        };
        let mut input = make(1)?;
        assert!(input.public().get("password").is_none());
        input.host = "192.168.1.2".to_string();
        input.password.clear();
        assert!(input.reuse(Some(make(2)?)).is_err());
        assert!(input.password.is_empty());
        input.reuse(Some(make(1)?))?;
        assert_eq!(input.password, "sample");
        input.user = "different".into();
        assert!(input.reuse(Some(make(1)?)).is_err());
        Ok(())
    }
}
