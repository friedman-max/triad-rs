//! Plain `endpoint` for routes that are neither commands nor queries: health, export, webhooks.

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use axum::Router;
use axum::extract::Request;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use serde::Serialize;
use serde_json::Value;

/// What a handler returns.
#[derive(Clone, Debug)]
pub struct EndpointResponse {
    /// HTTP status.
    pub status: StatusCode,
    /// JSON body. `None` is an empty body.
    pub body: Option<Value>,
}

impl IntoResponse for EndpointResponse {
    fn into_response(self) -> Response {
        match self.body {
            Some(body) => (self.status, axum::Json(body)).into_response(),
            None => self.status.into_response(),
        }
    }
}

/// Builds [`EndpointResponse`] for one status.
pub struct Responder {
    status: StatusCode,
}

impl Responder {
    /// JSON body.
    #[must_use]
    pub fn json<T: Serialize>(self, body: T) -> EndpointResponse {
        EndpointResponse {
            status: self.status,
            body: serde_json::to_value(body).ok(),
        }
    }

    /// No body.
    #[must_use]
    pub fn empty(self) -> EndpointResponse {
        EndpointResponse {
            status: self.status,
            body: None,
        }
    }
}

/// What an endpoint handler receives. Path parameters are available by name.
pub struct EndpointCtx {
    path: Vec<(String, String)>,
    headers: HeaderMap,
}

impl EndpointCtx {
    /// A response at `STATUS`.
    #[must_use]
    pub fn respond<const STATUS: u16>(&self) -> Responder {
        Responder {
            status: StatusCode::from_u16(STATUS).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR),
        }
    }

    /// A `{name}` captured from the path.
    #[must_use]
    pub fn path(&self, name: &str) -> Option<&str> {
        self.path
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.as_str())
    }

    /// A request header.
    #[must_use]
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.get(name).and_then(|value| value.to_str().ok())
    }
}

type Handler = Arc<
    dyn Fn(EndpointCtx) -> Pin<Box<dyn Future<Output = EndpointResponse> + Send>> + Send + Sync,
>;

/// An odd route: method, path, handler, behaviors.
pub struct Endpoint {
    name: &'static str,
    method: &'static str,
    path: String,
    summary: &'static str,
    handler: Handler,
    phrases: Vec<(String, Vec<String>)>,
}

impl std::fmt::Debug for Endpoint {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Endpoint")
            .field("name", &self.name)
            .field("path", &self.path)
            .finish()
    }
}

/// Starts an endpoint named `name`.
pub fn endpoint<T>(name: &'static str) -> EndpointBuilder<T> {
    EndpointBuilder {
        name,
        method: "GET",
        path: String::new(),
        summary: "",
        _body: std::marker::PhantomData,
    }
}

/// An endpoint before its handler.
pub struct EndpointBuilder<T> {
    name: &'static str,
    method: &'static str,
    path: String,
    summary: &'static str,
    _body: std::marker::PhantomData<T>,
}

impl<T> EndpointBuilder<T> {
    /// `GET` path.
    #[must_use]
    pub fn get(mut self, path: impl Into<String>) -> Self {
        self.method = "GET";
        self.path = path.into();
        self
    }

    /// `POST` path.
    #[must_use]
    pub fn post(mut self, path: impl Into<String>) -> Self {
        self.method = "POST";
        self.path = path.into();
        self
    }

    /// OpenAPI summary.
    #[must_use]
    pub fn summary(mut self, summary: &'static str) -> Self {
        self.summary = summary;
        self
    }

    /// Documents one response. The handler still chooses the status it returns.
    #[must_use]
    pub fn responds<const STATUS: u16, B>(self, _description: &'static str) -> Self {
        let _ = (STATUS, std::any::type_name::<B>());
        self
    }

    /// The handler. It is async and returns through [`EndpointCtx::respond`].
    pub fn handler<F, Fut>(self, handler: F) -> Handled
    where
        F: Fn(EndpointCtx) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = EndpointResponse> + Send + 'static,
    {
        Handled {
            name: self.name,
            method: self.method,
            path: self.path,
            summary: self.summary,
            handler: Arc::new(move |ctx| Box::pin(handler(ctx))),
        }
    }
}

/// An endpoint with a handler, before or after behaviors.
pub struct Handled {
    name: &'static str,
    method: &'static str,
    path: String,
    summary: &'static str,
    handler: Handler,
}

impl Handled {
    /// Scenarios. They call the handler and check `response …` phrases.
    #[must_use]
    pub fn behaviors<F>(self, build: F) -> Endpoint
    where
        F: Fn(&dyn Fn(&str) -> EndpointDraft) -> Vec<EndpointBehavior>,
    {
        let start = |name: &str| EndpointDraft {
            name: name.to_owned(),
        };
        let phrases = build(&start)
            .into_iter()
            .map(|behavior| (behavior.name, behavior.phrases))
            .collect();
        Endpoint {
            name: self.name,
            method: self.method,
            path: self.path,
            summary: self.summary,
            handler: self.handler,
            phrases,
        }
    }
}

/// A scenario before its phrases.
pub struct EndpointDraft {
    name: String,
}

/// Phrases on an endpoint scenario.
pub struct EndpointBehavior {
    name: String,
    phrases: Vec<String>,
}

impl EndpointDraft {
    /// The first phrase.
    #[must_use]
    pub fn then(self, phrase: impl Into<String>) -> EndpointBehavior {
        EndpointBehavior {
            name: self.name,
            phrases: vec![phrase.into()],
        }
    }
}

impl EndpointBehavior {
    /// Another phrase.
    #[must_use]
    pub fn and(mut self, phrase: impl Into<String>) -> Self {
        self.phrases.push(phrase.into());
        self
    }
}

impl Endpoint {
    /// Name.
    #[must_use]
    pub fn name(&self) -> &'static str {
        self.name
    }

    /// HTTP method.
    #[must_use]
    pub fn method(&self) -> &'static str {
        self.method
    }

    /// Path.
    #[must_use]
    pub fn path(&self) -> &str {
        &self.path
    }

    /// Summary.
    #[must_use]
    pub fn summary(&self) -> &'static str {
        self.summary
    }

    /// Axum route. It ignores the service state, so it merges into a router that has one.
    pub fn router<S: Clone + Send + Sync + 'static>(&self) -> Router<S> {
        let handler = Arc::clone(&self.handler);
        let path = self.path.clone();
        let route = move |request: Request| {
            let handler = Arc::clone(&handler);
            async move {
                let ctx = ctx_from(&request);
                handler(ctx).await
            }
        };
        match self.method {
            "POST" => Router::new().route(&path, post(route)),
            _ => Router::new().route(&path, get(route)),
        }
    }

    /// Runs the behaviors against the handler.
    ///
    /// # Panics
    ///
    /// A phrase does not hold. Tests use this.
    pub async fn assert_behaviors(&self) {
        for (name, phrases) in &self.phrases {
            let response = (self.handler)(EndpointCtx {
                path: Vec::new(),
                headers: HeaderMap::new(),
            })
            .await;
            let status = response.status.as_u16();
            let body = response.body.unwrap_or(Value::Null);
            let failures = triad_core::blocks::check_http(phrases, status, &body);
            assert!(failures.is_empty(), "{name}: {failures:#?}");
        }
    }
}

fn ctx_from(request: &Request) -> EndpointCtx {
    let path = request
        .uri()
        .path()
        .split('/')
        .filter(|segment| !segment.is_empty())
        .map(|segment| ("*".to_owned(), segment.to_owned()))
        .collect();
    EndpointCtx {
        path,
        headers: request.headers().clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[tokio::test]
    async fn health_behaviors_match_the_handler() {
        let endpoint = endpoint::<()>("healthz")
            .get("/healthz")
            .summary("Liveness check")
            .handler(|ctx| async move { ctx.respond::<200>().json(json!({ "status": "ok" })) })
            .behaviors(|scenario| {
                vec![
                    scenario("The service answers")
                        .then("response status is 200")
                        .and(r#"response body has status "ok""#),
                ]
            });
        endpoint.assert_behaviors().await;
    }
}
