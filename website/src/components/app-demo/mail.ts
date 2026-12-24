/**
 * The mail in the demo. Newest first, so that a day's conversations stand
 * together. Counts are worked out from it, never written down.
 */

export interface Person {
  email: string;
  name?: string;
}

export interface Attachment {
  name: string;
  type: string;
}

export interface Message {
  attachments?: Attachment[];
  body: string;
  from: Person;
  to: string;
  when: string;
}

export type Folder = "Archive" | "Inbox" | "Sent" | "Spam" | "Trash";

export interface Thread {
  account: string;
  /** A one-time code that the list offers to copy. */
  code?: string;
  day: string;
  /** What Create reply writes. Only people get replies. */
  draft?: string;
  folder: Folder;
  id: string;
  labels?: string[];
  messages: Message[];
  starred?: boolean;
  subject: string;
  time: string;
  unread?: boolean;
}

export const accounts = [
  { email: "davut@example.com", provider: "gmail" },
  { email: "hello@example.org", provider: "apple" },
  { email: "work@example.net", provider: "outlook" },
];

export const labels = [
  { background: "#3c78d8", name: "Design", text: "#ffffff" },
  { background: "#8e63ce", name: "Personal", text: "#ffffff" },
  { background: "#a479e2", name: "Photos", text: "#ffffff" },
  { background: "#eaa041", name: "Updates", text: "#3c1f00" },
  { background: "#0b8043", name: "Work", text: "#ffffff" },
];

/** The time in the demo, a little after its newest mail. */
export const NOW = "10:45";

const [personal, side, work] = accounts.map(({ email }) => email) as [string, string, string];

/** Whose mail it is. */
export const ME = "Davut";

const maya = { email: "maya@example.com", name: "Maya Chen" };
const alex = { email: "alex@example.com", name: "Alex Morgan" };
const sam = { email: "sam@example.com", name: "Sam Rivera" };

export const mail: Thread[] = [
  {
    account: personal,
    day: "Today",
    draft:
      "Hi Maya,\n\nYes, we can print both A3 and A4 posters for Friday. How many of each do you need?",
    folder: "Inbox",
    id: "posters",
    labels: ["Design", "Work"],
    messages: [
      {
        body: "Hi Maya,\n\nThe posters look great. When do you need them?",
        from: { email: personal, name: ME },
        to: maya.email,
        when: "Yesterday, 16:05",
      },
      {
        body: "Friday morning, before the doors open. I still have to fix the date on the small one.",
        from: maya,
        to: personal,
        when: "Yesterday, 17:30",
      },
      {
        attachments: [
          { name: "poster-a3.pdf", type: "PDF" },
          { name: "poster-a4.pdf", type: "PDF" },
        ],
        body: "Can we print both A3 and A4 posters for Friday?",
        from: maya,
        to: personal,
        when: "10:42",
      },
    ],
    subject: "Posters for Friday",
    time: "10:42",
    unread: true,
  },
  {
    account: side,
    code: "482913",
    day: "Today",
    folder: "Inbox",
    id: "code",
    messages: [
      {
        body: "Use 482913 to sign in to your library account.\n\nThe code works for 10 minutes. If you didn't ask for it, you can ignore this email.",
        from: { email: "signin@library.example", name: "City Library" },
        to: side,
        when: "10:31",
      },
    ],
    subject: "Your sign-in code",
    time: "10:31",
    unread: true,
  },
  {
    account: personal,
    day: "Today",
    draft: "Hi Alex,\n\nYes, please bring the tent. I'll take the stove and the good coffee.",
    folder: "Inbox",
    id: "weekend",
    messages: [
      {
        body: "Saturday morning works. Should we bring the tent?\n\nThe forecast says rain on Sunday, so maybe the big one.",
        from: alex,
        to: personal,
        when: "09:18",
      },
    ],
    subject: "Weekend plans",
    time: "09:18",
    unread: true,
  },
  {
    account: personal,
    day: "Yesterday",
    draft: "Hello,\n\nThat works. I'll send both files by Wednesday and pick the posters up on Friday.",
    folder: "Inbox",
    id: "prices",
    labels: ["Work"],
    messages: [
      {
        body: "We can print A3 and A4. Send the files by Wednesday for Friday pickup.\n\nA3 is 1.80 each and A4 is 0.95 each, both on matte paper.",
        from: { email: "orders@example.net", name: "Corner Print" },
        to: personal,
        when: "Yesterday, 15:12",
      },
    ],
    subject: "Poster prices",
    time: "Yesterday",
  },
  {
    account: work,
    day: "Yesterday",
    draft: "Hi Jonas,\n\nThanks for the notes. Tuesday at 10:00 works for me.",
    folder: "Inbox",
    id: "notes",
    messages: [
      {
        body: "Here is what we agreed on:\n\nWe keep the old menu until spring. Lena asks two more suppliers. We meet again on Tuesday at 10:00.",
        from: { email: "jonas@example.net", name: "Jonas Weber" },
        to: work,
        when: "Yesterday, 14:40",
      },
    ],
    subject: "Notes from the meeting",
    time: "Yesterday",
  },
  {
    account: personal,
    day: "Yesterday",
    folder: "Inbox",
    id: "digest",
    labels: ["Updates"],
    messages: [
      {
        body: "12 issues completed across 3 projects.\n\nWebsite: 7 completed, 2 left. Posters: 4 completed, 1 left. Autumn market: 1 completed, 9 left.",
        from: { email: "digest@tracker.example", name: "Tracker" },
        to: personal,
        when: "Yesterday, 09:00",
      },
    ],
    subject: "Your weekly digest",
    time: "Yesterday",
  },
  {
    account: personal,
    day: "Yesterday",
    folder: "Sent",
    id: "keys",
    messages: [
      {
        body: "Hi Lena,\n\nThe keys are at the front desk. Please lock the side door too.",
        from: { email: personal, name: ME },
        to: "lena@example.com",
        when: "Yesterday, 08:20",
      },
    ],
    subject: "Keys for the hall",
    time: "Yesterday",
  },
  {
    account: personal,
    day: "Sunday",
    draft: "Hi Nora,\n\nThese are lovely. The last one is my favorite too. Can I print it?",
    folder: "Inbox",
    id: "photos",
    labels: ["Personal", "Photos"],
    messages: [
      {
        attachments: [
          { name: "berlin-01.jpg", type: "JPG" },
          { name: "berlin-02.jpg", type: "JPG" },
          { name: "berlin-03.jpg", type: "JPG" },
          { name: "weekend-map.pdf", type: "PDF" },
        ],
        body: "I finally sorted these. The last one is my favorite.\n\nI put our route on the map as well, for next time.",
        from: { email: "nora@example.com", name: "Nora Patel" },
        to: personal,
        when: "Sun, 18:26",
      },
    ],
    starred: true,
    subject: "Photos from Berlin",
    time: "Sun",
  },
  {
    account: side,
    day: "Sunday",
    draft: "Hi Priya,\n\nThursday is perfect. I'll bring dessert.",
    folder: "Inbox",
    id: "dinner",
    messages: [
      {
        body: "Are you free on Thursday? I found the dumpling recipe.",
        from: { email: "priya@example.com", name: "Priya Shah" },
        to: side,
        when: "Sun, 12:03",
      },
    ],
    subject: "Dinner on Thursday?",
    time: "Sun",
  },
  {
    account: personal,
    day: "Friday",
    folder: "Spam",
    id: "lighthouse",
    messages: [
      {
        body: "Congratulations! Send us your address today and we will ship the lighthouse.",
        from: { email: "winner@prizes.example", name: "Prize Office" },
        to: personal,
        when: "Fri, 23:58",
      },
    ],
    subject: "You have won a lighthouse",
    time: "Fri",
  },
  {
    account: personal,
    day: "Friday",
    draft: "Hi Sam,\n\nThank you, I'll pay it this week.",
    folder: "Inbox",
    id: "invoice",
    messages: [
      {
        body: "Hi Sam,\n\nCould you send me the invoice for October?",
        from: { email: personal, name: ME },
        to: sam.email,
        when: "Fri, 09:10",
      },
      {
        attachments: [{ name: "invoice-october.pdf", type: "PDF" }],
        body: "Attached is the invoice for last month. Thanks again!",
        from: sam,
        to: personal,
        when: "Fri, 11:34",
      },
    ],
    subject: "Invoice for October",
    time: "Fri",
  },
];
