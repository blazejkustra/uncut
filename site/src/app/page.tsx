// The landing page (was site/index.html): the hero with its WebGPU background, the launch film, a section per feature,
// privacy and the closing call.
import type { Metadata } from "next";
import { Fragment, type ReactNode } from "react";
import AgentPlayback from "../components/motion/AgentPlayback.tsx";
import CriticPlayback from "../components/motion/CriticPlayback.tsx";
import TimelineShot from "../components/motion/TimelineShot.tsx";
import TranscriptWords from "../components/motion/TranscriptWords.tsx";
import DownloadButtons from "../components/DownloadButtons.tsx";
import HeroFx from "../components/HeroFx.tsx";
import JsonLd from "../components/JsonLd.tsx";
import LaunchFilm from "../components/LaunchFilm.tsx";
import ScrollReveal from "../components/ScrollReveal.tsx";
import { ClaudeMark, CodexMark } from "../components/Icons.tsx";
import SiteFooter from "../components/SiteFooter.tsx";
import SiteHeader from "../components/SiteHeader.tsx";
import ZoomShot from "../components/ZoomShot.tsx";
import { alternates, DOWNLOAD_URL, REPO_URL, SITE_NAME, SITE_URL } from "../lib/site.ts";
import "./motion.css";

const DESCRIPTION =
  "Uncut is an AI-first video editor for the Mac. It runs your installed Claude Code or Codex, which edits with you on a real timeline. Free and open source.";

export const metadata: Metadata = {
  title: { absolute: "Uncut: edit videos by talking to an agent" },
  description: DESCRIPTION,
  alternates: alternates("/"),
  openGraph: {
    type: "website",
    title: "Uncut, the open-source AI video editor",
    description: "Edit videos by talking to an agent. An AI-first video editor for the Mac.",
    url: `${SITE_URL}/`,
    images: [`${SITE_URL}/assets/img/og.jpg`],
  },
  twitter: { card: "summary_large_image" },
};

/** The heading's words as separate spans, so each can rise in on its own (globals.css, .hero h1 .w). */
function Words({ text }: { text: string }) {
  return text.split(" ").map((word, i) => (
    <Fragment key={i}>
      {i > 0 ? " " : null}
      <span className="w">{word}</span>
    </Fragment>
  ));
}

const MORE: Array<[string, string]> = [
  ["Sound and music", "A built-in sound library, online sound search and music ducked under speech."],
  ["Effects and looks", "Filters, colour looks, transitions and text animations, previewed on the GPU."],
  ["Plugins", "Looks, components, checks and agent tools in a folder, with a catalog to browse."],
  ["Export", "H.264, HEVC or ProRes, loudness for social or broadcast, optional subtitles."],
];

type FeatureProps = {
  id?: string;
  title: string;
  line: string;
  flip?: boolean;
  size?: "narrow" | "wide";
  layout?: "stacked" | "broad";
  children: ReactNode;
};

/** A headline and one line beside a picture from the app; flip puts the picture on the left. On desktop, stacked puts the headline above a full-width picture and broad gives the picture the larger share. */
function Feature({ id, title, line, flip, size, layout, children }: FeatureProps) {
  return (
    <section id={id}>
      <div className={["wrap feature", flip && "flip", layout].filter(Boolean).join(" ")}>
        <div data-reveal="" className="copy">
          <h2>{title}</h2>
          <p className="sub">{line}</p>
        </div>
        <figure className={size ? `panel ${size}` : "panel"} data-reveal="">
          {children}
        </figure>
      </div>
    </section>
  );
}

export default function Home() {
  return (
    <>
      <JsonLd
        data={{
          "@context": "https://schema.org",
          "@type": "SoftwareApplication",
          name: SITE_NAME,
          description: DESCRIPTION,
          url: `${SITE_URL}/`,
          applicationCategory: "MultimediaApplication",
          operatingSystem: "macOS 14 or later",
          downloadUrl: DOWNLOAD_URL,
          codeRepository: REPO_URL,
          license: `${REPO_URL}/blob/main/LICENSE`,
          offers: { "@type": "Offer", price: "0", priceCurrency: "USD" },
        }}
      />
      <SiteHeader />

      <main id="main">
        <div className="hero">
          <HeroFx />
          <div className="wrap">
            <div className="hero-copy">
              <h1>
                <Words text="Edit videos by talking to an agent" />
              </h1>
              <p className="lede">
                Uncut is a video editor for the Mac with an agent built in. It runs your installed{" "}
                <span className="who">
                  <ClaudeMark />
                  Claude{"\u00a0"}Code
                </span>{" "}
                or{" "}
                <span className="who">
                  <CodexMark />
                  Codex
                </span>
                . The agent plans the cut, edits a real timeline while you watch, and hands every change back to you to keep or undo.
              </p>
              <DownloadButtons />
              <p className="req">
                For Apple silicon Macs with macOS 14 or later. Free and open source. Uses code of FFmpeg licensed under the LGPLv2.1,{" "}
                <a href={`${REPO_URL}/blob/main/THIRD_PARTY_NOTICES`}>see the third-party notices</a>.
              </p>
            </div>
          </div>
          <div className="wrap wide">
            <ZoomShot
              className="shot"
              src="/assets/img/editor-v2.webp"
              width={2880}
              height={1720}
              fetchPriority="high"
              alt="The Uncut editor with a film made from NASA footage of Earth: six clips and a music file in the media panel, the title Above Earth over a desert coast seen from orbit in the preview, the agent's chat with a storyboard of 5 shots and a card of 13 edits with Undo, and a timeline with titles, six clips joined by transitions, and music."
            />
          </div>
        </div>

        <section id="film">
          <div className="wrap film">
            <div data-reveal="" className="copy">
              <h2>The launch film, made in Uncut</h2>
              <p className="sub">28 seconds, cut by the agent in Uncut itself. Turn the sound on in the player.</p>
            </div>
            <div data-reveal="">
              <LaunchFilm />
            </div>
          </div>
        </section>

        <Feature
          id="features"
          layout="stacked"
          title="It edits the timeline while you watch"
          line="Ask for a cut. A brief and a storyboard come first, then the edit lands on your timeline."
        >
          <AgentPlayback />
        </Feature>

        <Feature
          flip
          size="wide"
          layout="broad"
          title="A critic reviews the cut"
          line="A separate agent that never saw the chat scores rendered frames and sends weak edits back."
        >
          <CriticPlayback />
        </Feature>

        <section>
          <div className="wrap">
            <div data-reveal="" className="copy center">
              <h2>A real editor underneath</h2>
              <p className="sub">Each agent turn undoes in one step. Everything it does, you can do by hand.</p>
            </div>
            <TimelineShot>
              <img
                className="timeline-shot"
                src="/assets/img/timeline-v3.webp"
                width={2080}
                height={488}
                loading="lazy"
                alt="The timeline of the Above Earth film: a track with the title, a track with the lines Ninety minutes, once around and Past the solar array, the main track with shots of Earth from orbit, some joined by transitions, and the music with its fade in."
              />
            </TimelineShot>
          </div>
        </section>

        <Feature size="narrow" title="Cut the talk by its words" line="Transcription runs on your Mac. Fillers and long pauses go in one click.">
          <TranscriptWords>
            <img
              src="/assets/img/transcript-v2.webp"
              width={592}
              height={1076}
              loading="lazy"
              alt="The transcript panel: 2 fillers and 4 pauses over 0.5 s, each with a Remove button, a button to make captions, and the transcribed narration below with its fillers underlined and the length of each pause."
            />
          </TranscriptWords>
        </Feature>

        <Feature
          flip
          size="narrow"
          title="Titles, lower thirds and captions"
          line="Animated titles and end cards. Captions burn in or play word by word, with SRT and WebVTT in and out."
        >
          <img
            src="/assets/img/text-v2.webp"
            width={592}
            height={1314}
            loading="lazy"
            alt="The titles panel with a search field and text styles: title, text, lower third, big title, kicker and title, highlight word, caption, stroked title, outline and boxed label."
          />
        </Feature>

        <section>
          <div className="wrap">
            <div data-reveal="" className="copy center">
              <h2>Record straight into the project</h2>
              <p className="sub">Your screen, camera and mic. Add the Argent plugin for iOS simulators and Android emulators.</p>
            </div>
            <figure className="panel capture" data-reveal="">
              <img
                src="/assets/img/capture-v2.webp"
                width={592}
                height={980}
                loading="lazy"
                alt="The record panel with a screen and a camera chosen: a preview of a sample screen with the camera in its bottom right corner, the camera position, a microphone with its level, a switch for the sound of the Mac, and the Record button."
              />
            </figure>
          </div>
        </section>

        <section>
          <div className="wrap more">
            <h2 data-reveal="" className="copy">
              The rest of the edit
            </h2>
            <dl className="more-list">
              {MORE.map(([term, line]) => (
                <div key={term} data-reveal="">
                  <dt>{term}</dt>
                  <dd>{line}</dd>
                </div>
              ))}
            </dl>
          </div>
        </section>

        <section>
          <div className="wrap">
            <div data-reveal="" className="copy center">
              <h2>No Uncut account, no Uncut quotas</h2>
              <p className="sub">
                Your files stay on your Mac, and the agent runs on your own sign-in. Frames, transcripts and prompts go to its provider.{" "}
                <a href="/privacy/">Privacy notice</a>
              </p>
            </div>
          </div>
        </section>

        <section className="cta">
          <div className="wrap copy" data-reveal="">
            <h2>Start your next cut</h2>
            <p className="sub">Install Claude Code or Codex, then tell Uncut what to make.</p>
            <DownloadButtons />
            <p className="req">
              For Apple silicon Macs with macOS 14 or later. Uses code of FFmpeg licensed under the LGPLv2.1,{" "}
              <a href={`${REPO_URL}/blob/main/THIRD_PARTY_NOTICES`}>see the third-party notices</a>.
            </p>
          </div>
        </section>
      </main>

      <SiteFooter />
      <ScrollReveal />
    </>
  );
}
