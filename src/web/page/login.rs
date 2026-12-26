use leptos::prelude::*;

#[component]
pub fn LoginPage() -> impl IntoView {
    view! {
        <div class="login">
            <h1>"Login"</h1>
            <p>
                <a href="/api/v1/auth/google/login" target="_blank" rel="noopener noreferrer">
                    "Sign in with Google"
                </a>
            </p>
        </div>
    }
}
