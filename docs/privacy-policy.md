# Privacy Policy

Last updated: December 28, 2026

## Overview

Clawdex Mobile is a companion app for connecting to a bridge service that you run on your own machine. The app is designed for trusted private networking, such as LAN, VPN, or Tailscale. It is not a public multi-tenant shell service.

## Information Processed

Clawdex Mobile can process:

- Chat prompts and assistant responses
- Bridge connection details you enter in the app
- Terminal command text and command output returned by your bridge
- Git repository status, diffs, commit messages, and related metadata
- File or image attachments you choose to send
- Voice input audio used for speech-to-text features
- Images, web pages, diagrams and documents that your agents make
- The push token of your device, if you allow notifications

## How Information Is Used

The app uses this information to:

- connect your phone to your self-hosted bridge
- display and continue assistant threads
- execute approved terminal and Git workflows on infrastructure you control
- upload user-selected files and images to your own workflow
- support optional voice-to-text input
- notify you when an agent has finished or waits for you

## Storage and Retention

Clawdex Mobile does not define a separate cloud retention layer for your project data. Data is generally stored by services and infrastructure you control, including your local bridge, repository, logs, caches, and any model providers or integrations that you configure.

The native iPhone app keeps copies on your phone, so that chats open at once and nothing is sent twice: recent chats, the lists of your sessions and folders, pictures, documents and diffs you looked at, photos you sent, pictures of the pages your agents made, and the chart libraries those pages use. Pictures, files and libraries take at most 100 MB; the oldest are removed first. These copies are not part of your phone's backup. Remove a computer in the app and its copies are deleted, or delete all of them under Settings > Storage. Drafts, messages that wait to be sent, saved prompts and settings are kept until you delete them, and are part of the backup.

## Pages and Images From Your Agents

The native iPhone app shows the web pages, diagrams and images that your agents make. They come from your computer through your bridge. A page can run its own scripts. It is drawn in the chat as soon as you see it there, before you tap it.

Many pages use a public library, for example to draw a chart. The app lets a page load scripts, styles, fonts and images from these services only:

- jsDelivr, cdnjs (Cloudflare), unpkg and esm.sh
- D3, Plotly, Tailwind CSS, jQuery and Highcharts
- Google Fonts

When a page uses one of them, that service receives your IP address, technical details about your device and browser, and the address of the file the page asks for. The page chooses that address. The app itself sends no chats or files to these services. Their own privacy policies apply.

A page can read files that lie next to it on your computer, such as the data for a chart. The app blocks connections from pages to other addresses, and keeps no cookies and nothing that a page wants to store. Scripts from these services are kept on your phone and asked for again after 30 days. These limits lower the risk, but no such protection is complete.

Diagrams are drawn on your phone. An image from the web is loaded only when you tap it, and a link in a page is opened only after you agree. The website then receives your IP address.

## Push Notifications

If you allow notifications, your bridge sends them through the push service of Expo, which passes them on through Apple (iOS) or Google (Android). A notification can contain:

- the name of the agent, of the project folder and of your computer
- a short part of the agent's answer, or a question of the agent
- what an approval is about, for example the command
- an error message
- ids of the chat and of the approval, and the push token of your device

This text leaves your private network. Whole conversations, diffs and command output are not sent. You can turn notifications off in the app under Settings > Notifications, or in the settings of your phone.

## Sharing

Clawdex Mobile does not include advertising SDKs. Data may be transmitted to third-party model or infrastructure providers only when you configure and use those services as part of your own setup. Notifications, and what pages from your agents load, are described above.

## Security

Security depends on how you configure your bridge and network. The app is intended for trusted-network use. You are responsible for protecting bridge tokens, provider credentials, repository access, and device access.

## Your Responsibility

You are responsible for:

- operating the bridge only on systems you own or are authorized to control
- securing your network path and credentials
- reviewing commands, approvals, and repository actions before execution

## Contact

For support, use the project support channel:

https://github.com/Mohit-Patil/clawdex-mobile/issues
