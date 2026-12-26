//! Finding a Nextcloud server from the address a user typed.

use std::time::Duration;

use url::Url;

use crate::client::ServerStatus;
use crate::config::ClientConfig;
use crate::error::{NextcloudError, Result};

/// How long to wait for each address that is tried.
const PROBE_TIMEOUT: Duration = Duration::from_secs(10);

/// The folder Nextcloud is often installed in when it shares a host with other sites.
const COMMON_FOLDER: &str = "nextcloud";

/// Where the paths of Nextcloud's own pages start.
const PAGES: [&str; 6] = [
    "/index.php",
    "/apps/",
    "/login",
    "/settings/",
    "/remote.php",
    "/status.php",
];

/// A server found by [`discover_server`].
#[derive(Debug, Clone)]
pub struct DiscoveredServer {
    /// The base URL, with a trailing slash. When it starts with `http://` although the user
    /// did not ask for that, get their consent before sending a password.
    pub url: Url,
    pub status: ServerStatus,
}

/// Finds the Nextcloud server at `address`, which may lack a scheme (`cloud.example.com`) or
/// be the address of one of Nextcloud's pages copied from a browser.
///
/// For `cloud.example.com` these are tried in order, and the first that is a Nextcloud wins:
///
/// 1. `https://cloud.example.com`
/// 2. `http://cloud.example.com`
/// 3. `https://cloud.example.com/nextcloud`
/// 4. `http://cloud.example.com/nextcloud`
/// 5. wherever the home page redirects to, such as `https://cloud.example.com/files`
///
/// A scheme in `address` is respected, so `https://` never falls back to `http://`; so is a
/// path. Redirects are followed, and the address they lead to is the one returned.
pub async fn discover_server(address: &str, user_agent: &str) -> Result<DiscoveredServer> {
    let http = reqwest::Client::builder()
        .user_agent(user_agent)
        .timeout(PROBE_TIMEOUT)
        .build()?;

    let mut unreachable: Vec<String> = Vec::new();
    let mut first_error = None;
    let mut answered = false;
    let candidates = candidates(address)?;
    for candidate in &candidates {
        // What cannot be connected to at one path cannot be at another.
        if unreachable
            .iter()
            .any(|scheme| scheme == candidate.scheme())
        {
            continue;
        }
        match probe(&http, candidate).await {
            Ok(server) => return Ok(server),
            Err(NextcloudError::Http(e)) if e.is_connect() || e.is_timeout() => {
                unreachable.push(candidate.scheme().to_string());
                first_error.get_or_insert(NextcloudError::Http(e));
            }
            Err(_) => answered = true,
        }
    }

    // A host whose home page leads to Nextcloud may have it in a folder of any name.
    let mut tried = candidates.clone();
    for home in candidates.iter().filter(|url| url.path() == "/") {
        if unreachable.iter().any(|scheme| scheme == home.scheme()) {
            continue;
        }
        for target in redirect_targets(&http, home).await {
            if tried.contains(&target) {
                continue;
            }
            if let Ok(server) = probe(&http, &target).await {
                return Ok(server);
            }
            tried.push(target);
        }
    }

    match first_error {
        Some(e) if !answered => Err(e),
        _ => Err(NextcloudError::NotNextcloud {
            address: address.trim().to_string(),
        }),
    }
}

/// The base URLs to try for `address`, in order.
fn candidates(address: &str) -> Result<Vec<Url>> {
    let address = address.trim();
    let (schemes, rest): (&[&str], &str) = match address.split_once("://") {
        Some((scheme, rest)) => (&[scheme], rest),
        None => (&["https", "http"], address),
    };
    let rest = rest.split(['?', '#']).next().unwrap_or_default();
    // Only the path is searched for page names, as hosts may be called login.example.com.
    let page = PAGES.iter().filter_map(|page| rest.find(page)).min();
    let base = rest[..page.unwrap_or(rest.len())].trim_end_matches('/');

    let mut folders = vec![String::new()];
    if !base.contains('/') {
        folders.push(format!("/{COMMON_FOLDER}"));
    }
    folders
        .iter()
        .flat_map(|folder| schemes.iter().map(move |s| format!("{s}://{base}{folder}")))
        .map(|url| ClientConfig::normalize_url(&url))
        .collect()
}

/// The base URLs to try for the page that `home` redirects to; none if it cannot be opened.
async fn redirect_targets(http: &reqwest::Client, home: &Url) -> Vec<Url> {
    match http.get(home.clone()).send().await {
        // An error page still has the address that the redirects led to.
        Ok(response) => candidates(response.url().as_str()).unwrap_or_default(),
        Err(_) => Vec::new(),
    }
}

async fn probe(http: &reqwest::Client, base: &Url) -> Result<DiscoveredServer> {
    let response = http
        .get(base.join("status.php")?)
        .send()
        .await?
        .error_for_status()?;

    let mut url = response.url().clone();
    match url.path().strip_suffix("status.php").map(str::to_string) {
        Some(path) => {
            url.set_path(&path);
            url.set_query(None);
        }
        None => url = base.clone(),
    }
    Ok(DiscoveredServer {
        url,
        status: response.json().await?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    fn urls(address: &str) -> Vec<String> {
        let found = candidates(address).unwrap();
        found.into_iter().map(String::from).collect()
    }

    #[test]
    fn a_bare_host_is_tried_with_both_schemes_and_the_common_folder() {
        let expected = [
            "https://cloud.example.com/",
            "http://cloud.example.com/",
            "https://cloud.example.com/nextcloud/",
            "http://cloud.example.com/nextcloud/",
        ];
        assert_eq!(urls(" cloud.example.com/ "), expected);
        assert_eq!(urls("cloud.example.com/login?redirect_url=/apps"), expected);
        assert_eq!(urls("example.com:8443")[1], "http://example.com:8443/");
    }

    #[test]
    fn a_given_scheme_or_path_is_respected() {
        assert_eq!(
            urls("https://login.example.com"),
            [
                "https://login.example.com/",
                "https://login.example.com/nextcloud/"
            ]
        );
        assert_eq!(
            urls("example.com/cloud"),
            ["https://example.com/cloud/", "http://example.com/cloud/"]
        );
        assert_eq!(
            urls("https://example.com/cloud/index.php/apps/files/?dir=/"),
            ["https://example.com/cloud/"]
        );
        for invalid in ["", "https://", "ftp://example.com", "two words"] {
            assert!(candidates(invalid).is_err(), "{invalid}");
        }
    }

    /// Serves Nextcloud's status at `status_path` over plain HTTP, and redirects `/moved/`.
    async fn server(status_path: &'static str) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let host = listener.local_addr().unwrap().to_string();
        tokio::spawn(async move {
            while let Ok((mut stream, _)) = listener.accept().await {
                let mut request = vec![0; 4096];
                let read = stream.read(&mut request).await.unwrap_or(0);
                let request = String::from_utf8_lossy(&request[..read]).into_owned();
                let path = request.split(' ').nth(1).unwrap_or_default().to_string();
                let (head, body) = if path == status_path {
                    let status = r#"{"installed":true,"maintenance":false,"version":"35.0.4.1","versionstring":"35.0.4","edition":""}"#;
                    ("200 OK".to_string(), status)
                } else if path == "/moved/status.php" {
                    (format!("302 Found\r\nLocation: {status_path}"), "")
                } else if path == "/" && status_path == "/files/status.php" {
                    let login = "/files/index.php/login?redirect_url=/files/";
                    (format!("302 Found\r\nLocation: {login}"), "")
                } else {
                    ("200 OK".to_string(), "<html>Another site</html>")
                };
                let response = format!(
                    "HTTP/1.1 {head}\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{body}",
                    body.len()
                );
                let _ = stream.write_all(response.as_bytes()).await;
            }
        });
        host
    }

    #[tokio::test]
    async fn falls_back_to_http_and_to_the_common_folder() {
        let host = server("/status.php").await;
        let found = discover_server(&host, "test").await.unwrap();
        assert_eq!(found.url.as_str(), format!("http://{host}/"));
        assert_eq!(found.status.version_string, "35.0.4");

        let host = server("/nextcloud/status.php").await;
        let found = discover_server(&host, "test").await.unwrap();
        assert_eq!(found.url.as_str(), format!("http://{host}/nextcloud/"));

        // The user insisted on encryption, so there is no fallback.
        let insisted = discover_server(&format!("https://{host}"), "test").await;
        assert!(
            matches!(insisted, Err(NextcloudError::Http(_))),
            "{insisted:?}"
        );
    }

    #[tokio::test]
    async fn finds_the_folder_the_home_page_redirects_to() {
        let host = server("/files/status.php").await;
        let found = discover_server(&host, "test").await.unwrap();
        assert_eq!(found.url.as_str(), format!("http://{host}/files/"));

        // A path the user typed is respected.
        let typed = discover_server(&format!("{host}/other"), "test").await;
        assert!(
            matches!(typed, Err(NextcloudError::NotNextcloud { .. })),
            "{typed:?}"
        );
    }

    #[tokio::test]
    async fn follows_redirects_and_tells_other_sites_apart() {
        let host = server("/elsewhere/status.php").await;
        let found = discover_server(&format!("{host}/moved"), "test")
            .await
            .unwrap();
        assert_eq!(found.url.as_str(), format!("http://{host}/elsewhere/"));

        let other = discover_server(&host, "test").await;
        assert!(
            matches!(other, Err(NextcloudError::NotNextcloud { .. })),
            "{other:?}"
        );

        let nobody = discover_server("127.0.0.1:1", "test").await;
        assert!(matches!(nobody, Err(NextcloudError::Http(_))), "{nobody:?}");
    }
}
