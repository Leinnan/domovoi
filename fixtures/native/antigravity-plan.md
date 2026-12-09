# Site refresh

## Site map

The new site keeps the docs where they are and adds a blog beside them.

```mermaid
flowchart TD
  Home[Home] --> Docs[Docs]
  Home --> Blog[Blog index]
  Blog --> Post[Post]
  Docs --> Guide[Guide]
  Guide --> Api[API reference]
```

## Landing page

One row, left to right: the visitor, the hero, and the two ways in.

```mermaid
flowchart LR
  Visit[Visit] --> Hero[Hero]
  Hero --> Docs[Docs]
  Hero --> Start[Get started]
  Start --> Install[Install]
  Install --> Thread[First thread]
```
