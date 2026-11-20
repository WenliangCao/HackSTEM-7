# HackSTEM — AI Safety Innovation for Field Operations

## University Hackathon Challenge Brief

> Conversion note: This is a full-text Markdown conversion of [HackSTEM_Proposal_Organized.docx.pdf](https://github.com/WenliangCao/HackSTEM-7/blob/223224e8e47b9c226ee7398edc701d936e608e95/HackSTEM_Proposal_Organized.docx.pdf) (10 pages), not a summary. The original English wording and example values are preserved. Repeated page headers, footers, and the printed table of contents have been omitted; line wrapping and PDF spacing artifacts have been normalized. Tables are represented as Markdown tables. The workflow diagram and Python screenshot have been transcribed into readable text and code below.

Design an AI-powered mobile assistant that turns weather forecasts into practical, role-aware safety decisions.

**Core operational question**

> Can I safely perform this task, at this place, at this time?

## 1. Challenge Overview

### 1.1. The Challenge

How can AI deliver safety-critical weather alerts in remote locations where connectivity is unreliable or unavailable?

Field technicians working on critical infrastructure at wind farms often operate in isolated or exposed environments where weather conditions can become dangerous very quickly. Strong winds, lightning, heavy rain, poor visibility or sudden changes in conditions can directly affect the safety of planned tasks.

The challenge is to design an AI-powered mobile safety assistant that uses weather forecasts and lightning data to transform raw environmental conditions into practical, actionable safety guidance for field personnel.

The goal is not just to show weather data, but to help users answer a simple operational question:

> Can I safely perform this task, at this place, at this time?

### 1.2 What participants should build

Participants should design and prototype an application that:

- consumes forecast data from the provided API,
- interprets the weather situation in terms of operational risk,
- adapts the response to the type of task and/or user context,
- provides clear alerts and recommended actions,
- and works in a mobile-first, low-connectivity-friendly way.

The prototype should demonstrate how meteorological data can be converted into a simple and practical experience for a field technician.

### 1.3. Expected User Experience

The proposed solution is an AI-powered Field Safety Assistant.

Instead of functioning as a traditional weather app, it should act as a decision-support assistant that helps users understand:

- what weather risks are relevant now,
- why they matter,
- who is affected,
- what action should be taken,
- and when conditions are expected to improve.

The application should focus on operational decisions, not just weather visualization.

### Figure 1. Example solution workflow

*From forecast data to role-aware decisions and alerts. The following text transcribes the diagram on PDF page 4.*

**Solution Workflow: AI-Powered Field Safety Assistant**

From weather and lightning data to role-aware safety decisions and alerts.

**Data flow:** Omterra data platform → API access → AI-powered field safety assistant application → Users (Roles) → Outputs to the user.

- **Omterra data platform:** Forecast database (weather & lightning data).
- **API access:** Weather & lightning data.
- **AI-powered field safety assistant application:**
  - **Hazard detection:** e.g. high wind, lightning, rain.
  - **Threshold logic:** By role and activity.
  - **AI agent:** Analysis, explanation and advice.
  - **Recommendation engine:** Go / no-go, safest work window.
- **Users (Roles):**
  - **Site Technician:** Execute field tasks (e.g. blade repair).
  - **Site Manager:** Plan and coordinate daily operations.
- **Outputs to the user:**
  - **Safety alerts:** e.g. high wind, lightning.
  - **Safest work window:** e.g. 08:00 – 12:00.
  - **Go / No-Go recommendation.**
  - **Explanation of risk:** What, why and who is affected.
  - **Fallback concept:** Offline mode, cached info or simulated SMS/notification.

**Workflow at a glance:**

1. **Ingest forecast data** (from Omterra).
2. **Assess risk** (by role and activity).
3. **Generate AI advice** (recommendation and explanation).
4. **Deliver to the user** (app, notification or fallback).

## 2. Users, roles and planning horizons

The solution should adapt its analysis to the user role and the activity. Two roles and six representative tasks define the operational scenarios for the challenge.

| Role | Primary focus | Main question | Planning horizon |
| --- | --- | --- | --- |
| Site Manager | Planning, scheduling, resource optimization and H&S compliance | Which days next week are suitable for field work? | Up to 7 days |
| Site Technician | Personal safety and task feasibility | Will it be safe to work tomorrow? | 24 hours |

### 2.1 Site Manager: Planning and optimization

- Early weather-risk alerts for the coming week.
- Identification of suitable days and work windows.
- Reduction of technician idle time and avoidable downtime.

### 2.2 Site Technician: Operational safety

- Clear, simple alerts for the next working day.
- A direct assessment of whether site work is safe.
- Visibility of the main weather hazards and recommended action.

## 3. Operational scenarios

### 3.1 Site access and work authorization

**Site Manager | Critical priority**

**Context:** Daily decision on whether technicians can safely access the wind farm and begin planned activities.

**Key risks:** Lightning, strong winds, heavy precipitation, snow/ice, extreme temperatures and poor visibility.

**Required weather window:** Suitable conditions throughout the planned working period.

**Why it is distinctive:** Broad operational envelope because it is a general authorization decision.

### 3.2 Major corrective maintenance

**Site Manager | High priority**

**Context:** Unplanned corrective work involving heavy components, cranes, multiple technicians and extended outdoor exposure.

**Key risks:** Crane instability, wind and gusts, lightning, heat/cold stress, precipitation, slippery surfaces and icing.

**Required weather window:** At least 5 consecutive suitable hours.

**Why it is distinctive:** Overall safe maintenance window.

### 3.3 Crane operation

**Site Manager | Medium priority**

**Context:** Planned lifting of blades, gearbox, generator or nacelle using a mobile or crawler crane.

**Key risks:** Suspended-load instability, gusts, lightning, poor visibility, precipitation and icing.

**Required weather window:** At least 4 consecutive suitable hours.

**Why it is distinctive:** More wind-sensitive than general corrective maintenance.

### 3.4 Blade replacement after severe damage or burnout

**Site Technician | Critical priority**

**Context:** Replacement after structural failure, major lightning damage or another critical event. Requires lifting, work at height and precise positioning.

**Key risks:** Uncontrolled blade movement, strong gusts, crane instability, lightning, precipitation, icing and reduced visibility.

**Required weather window:** At least 5 consecutive suitable hours.

**Why it is distinctive:** Most wind-sensitive task in the challenge.

### 3.5 Blade delamination repair

**Site Technician | High priority**

**Context:** High-altitude composite repair, typically using rope access or a working platform.

**Key risks:** Gusts at height, lightning, precipitation, moisture, icing and temperature-dependent repair or curing conditions.

**Required weather window:** At least 3 consecutive suitable hours.

**Why it is distinctive:** Combines wind, moisture and temperature constraints.

### 3.6 Tower and nacelle inspection or troubleshooting

**Site Technician | Medium priority**

**Context:** Access to inspect equipment, investigate alarms, identify faults and perform minor corrective work.

**Key risks:** Lightning, strong winds during access, ice fall, precipitation and heat/cold exposure.

**Required weather window:** At least 2 consecutive suitable hours.

**Why it is distinctive:** Shortest and least weather-restrictive technician scenario.

### 3.7 Scenario comparison

| Role | Task | Weather window | Main constraint |
| --- | --- | --- | --- |
| Site Manager | Site access and authorization | Working period | General personnel safety |
| Site Manager | Major corrective maintenance | 5 h | Overall safe maintenance window |
| Site Manager | Crane operation | 4 h | Wind and gusts |
| Site Technician | Blade replacement | 5 h | Most restrictive wind conditions |
| Site Technician | Blade delamination repair | 3 h | Wind, moisture and temperature |
| Site Technician | Tower/nacelle inspection | 2 h | Short safe-access window |

## 4. Example use case

### 4.1 Example Role: Site Technician. Example Activity: Blade Delamination Repair

The user selects:

- location / site,
- task to be performed,
- the planned time window.

The application then returns:

- overall safety status,
- main hazards (e.g. lightning, strong wind),
- recommendation (go / no-go / delay),
- safest working window,
- short explanation of the reason.

### 4.2 Illustrative output

| Field | Value |
| --- | --- |
| Task | Blade repair |
| Location | Wind farm X |
| Time | Tomorrow morning |
| Safety status | Caution |
| Recommended action | Perform the task between 08:00 and 12:00 |
| Why | Wind is acceptable in the morning, but lightning probability increases after 14:00. |

### 4.3 Parameters to be confirmed on the hackathon day

- Variable thresholds
- Location
- Period in which tasks should be assessed or scheduled

## 5. Minimum functional requirements

The solution should aim to include the following:

### 5.1 Risk intelligence

- Connect to the provided API and consume forecast data.
- Identify hazards relevant to the selected activity.
- Combine variables into a meaningful operational risk view.

### 5.2 AI-powered decision support

- Convert environmental data into a simple risk level.
- Provide a concise recommendation or suggested action.
- Explain the recommendation in plain language.

### 5.3 Mobile-first user experience

- Design primarily for a mobile phone.
- Make information understandable within seconds.
- Prioritize field personnel rather than weather experts.

### 5.4 Alerting concept

- Show how alerts reach the user.
- Consider app notifications, fallback logic or simulated SMS/broadcast.
- A real telecom implementation is not required.

### 5.5 Cost and scalability

- Teams should explain how the proposed solution could be deployed in a cost-effective and scalable way.

## 6. Optional advanced ideas

Teams can go beyond the minimum solution by including one or more of the following:

- **Role-aware alerts:** Different users receive different alerts for the same weather situation.
- **Activity-aware recommendations:** Risk logic changes according to the maintenance task.
- **Scenario simulator:** Answer what-if questions, such as moving a task to another day.
- **Offline or low-connectivity mode:** Use cached information, degraded mode or fallback alerts.

These are not mandatory, but they can help teams build a stronger proposal.

### 6.1 Example what-if questions

- Can I move this task from Tuesday to Wednesday?
- Can one technician safely perform two tasks at the same site tomorrow?
- What is the earliest time window for this maintenance activity?

## 7. Suggested maturity levels

To give teams flexibility, the challenge can be approached at different ambition levels:

- **Level 1 - Weather Hazard Monitor:** Weather and lightning visualization, simple thresholds and alerts.
- **Level 2 - Role / Activity-Aware Assistant:** Different users or tasks, personalized thresholds and tailored recommendations.
- **Level 3 - AI Decision Support:** Natural-language explanations, best work windows, summaries and what-if scenarios.
- **Level 4 - Resilient / Offline Alerting:** Cached mode, fallback communication and simulated SMS, broadcast or emergency logic.

## 8. What the organizers provide

- Access to a weather forecast API.
- Description of the available meteorological data.
- Technical guidance.
- Challenge context and sample operational scenarios.

The forecast data should be treated as the operational weather input on which teams build their solution.

## 9. Expected deliverables

Each team should deliver:

1. A prototype: mobile app, web app, dashboard, assistant or hybrid concept.
2. A short user journey: who the user is, the problem they face and how the solution helps.
3. A brief technical approach: API/data use, alert generation and use of AI.
4. A short deployment concept: scalability and what would be required to make the solution real.

## 10. Technical support: Weather forecast API

### 10.1 API access

Participants will be provided with access to a weather forecast API during the hackathon.

The API allows users to retrieve meteorological forecast data for a specific geographical location and time period. Access details, including the API endpoint and dataset identifiers, will be shared with registered participants at the beginning of the hackathon.

### 10.2 Integration capabilities

The API supports programmatic data retrieval through HTTP requests, allowing participants to integrate meteorological information into their solutions. Participants will receive a working request example and technical instructions to facilitate integration.

Participants will be able to:

- Select a geographical location using latitude and longitude coordinates.
- Define the time period for which weather data is required.
- Request specific meteorological variables by their corresponding identifiers or retrieve all available variables in a single request.
- Retrieve and process the resulting weather data within their applications.

This flexibility allows users to select the environmental parameters most relevant to their proposed operational scenarios.

API connection details and dataset access information will be distributed exclusively to registered hackathon participants during the event. The API should only be accessed using the information and permissions provided by the organizers.

### 10.3 Data format and technology

Weather data will be provided in a structured format suitable for programmatic processing (JSON or CSV). Participants may process, transform, and store the retrieved information according to their solution architecture. They are not required to use any specific programming language, data analysis library or storage format.

### 10.4 Simplified Python example

The following example illustrates how to retrieve weather data from the API using Python. It demonstrates how to specify a location, define a time period and request the available meteorological variables:

*Transcribed from the code screenshot on PDF page 10; the placeholder endpoint, example dates, and coordinates are retained from the source.*

```python
import requests
import pandas as pd

# API endpoint
url_api = "[API_ENDPOINT]"

# Define location and time period
date_ini = '2025-01-01'
date_end = '2025-01-10'

# Convert to timestamp (https://www.epochconverter.com)
from_timestamp = int(pd.Timestamp(date_ini).timestamp() * 1000)
to_timestamp = int(pd.Timestamp(date_end).timestamp() * 1000)

params = {
    "from": from_timestamp,
    "to": to_timestamp,
    "coordinates": [{"lat": 52.27, "lon": 8.444}],
    "variables": []
}

response = requests.post(url_api, json=params)

if response.ok:
    weather_data = response.json()
    print(weather_data)
else:
    print("Error:", response.status_code)
```

**Note:** This is a simplified Python example intended to illustrate the API integration process. The actual endpoint and available variable identifiers will be provided during the hackathon. Python is not mandatory; any programming language or technology can be used.
