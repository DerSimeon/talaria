# Register Talaria with Microsoft

Outlook.com and Microsoft 365 only accept a sign-in through the browser. For that, Microsoft wants to
know the app. You register it once and get a **client ID**. The ID is not a secret.

You need a Microsoft account with a Microsoft Entra directory. If the admin center says you have none,
a free Azure account at <https://azure.microsoft.com/free> creates one.

## 1. Create the registration

1. Open <https://entra.microsoft.com> and sign in.
2. Go to **Entra ID > App registrations > New registration**.
3. **Name:** `Talaria`. People see it on the sign-in page.
4. **Supported account types:** choose **Any Entra ID Tenant + Personal Microsoft accounts**.
   Any other choice locks out Outlook.com or other companies.
5. Leave **Redirect URI** empty and select **Register**.
6. On the **Overview** page, copy the **Application (client) ID**.

## 2. Allow the way back from the browser

1. In the registration, open **Authentication**.
2. Select **Add a platform** (or **Add redirect URI**), then **Mobile and desktop applications**.
3. Under custom redirect URIs enter exactly `http://localhost` and save.

Do not add a port: Microsoft ignores it for `localhost`, and Talaria picks a free one each time. Do not
choose "Web" or "Single-page application", or the sign-in fails. Do not create a client secret. The
switch "Allow public client flows" can stay off.

## 3. Name the permissions

1. Open **API permissions > Add a permission > APIs my organization uses** and search for
   **Office 365 Exchange Online**. If it is not listed, skip this step: Talaria asks for the same
   permissions during sign-in.
2. Choose **Delegated permissions** and tick `IMAP.AccessAsUser.All`, `POP.AccessAsUser.All` and
   `SMTP.Send`.
3. Under **Microsoft Graph > Delegated permissions**, tick `offline_access`.

Never choose "Application permissions": they reach every mailbox of a company.

## 4. Put the ID into Talaria

Open `src-tauri/providers.json`, set `"client_id"` of the entry `microsoft`, and build again. The file is
compiled into the app.

## If a sign-in fails

| What you see | What to do |
|---|---|
| `AADSTS50011` in the browser | The redirect URI is missing or of the wrong kind. See step 2. |
| `AADSTS700016` | The client ID is wrong, or step 1.4 has another account type. |
| `AADSTS65001`, or "Need admin approval" | The company allows apps only through its administrator, who has to approve Talaria. |
| Outlook.com refuses after the browser said yes | In Outlook.com, open **Settings > Mail > Forwarding and IMAP** and turn on IMAP or POP access. |
| Receiving works, sending is refused | The company has turned off SMTP sign-in. Its administrator can allow it for the mailbox ("Authenticated SMTP"). |

Sources, read in December 2026:
[scopes and XOAUTH2](https://learn.microsoft.com/en-us/exchange/client-developer/legacy-protocols/how-to-authenticate-an-imap-pop-smtp-application-by-using-oauth),
[redirect URIs](https://learn.microsoft.com/en-us/entra/identity-platform/reply-url),
[registration](https://learn.microsoft.com/en-us/entra/identity-platform/quickstart-register-app),
[Outlook.com servers](https://support.microsoft.com/en-us/office/pop-imap-and-smtp-settings-for-outlook-com-d088b986-291d-42b8-9564-9c414e2aa040).
